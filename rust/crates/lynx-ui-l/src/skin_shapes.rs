//! Port of the pure geometry of the header, buttons, switches, selectors and wells in
//! `src/ui/PluginSkin.cpp` (the Glow kit). Colours, gradients, clipping and stroking are host glue.

use crate::picker_view::RectF;
use crate::skin_meter::value_plate_shadow_height;

/// A rect too, kept a helper here: `x`/`y`/`w`/`h` with the C++ int casts where they draw.
fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

fn with_height(r: RectF, h: f32) -> RectF {
    rect(r.x, r.y, r.w, h)
}

/// The header's gradient spans and glass lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderGeometry {
    /// The accent wash: from x1 (opaque) to x2 (clear).
    pub wash_x1: f32,
    pub wash_x2: f32,
    /// The brand red at the right, fading left.
    pub brand_x1: f32,
    pub brand_x2: f32,
    /// The sheen over the top half.
    pub glass: RectF,
    /// The lit accent edge: its length (at most 640 px) and the glow and line rects.
    pub line_width: f32,
    pub glow: RectF,
    pub line: RectF,
    /// The crisp top highlight and the dark bottom lip.
    pub top_highlight_y: i32,
    pub bottom_shadow_y: i32,
}

/// `headerBar` (Glow): the wash starts 70 px in and covers at most 60 % of the width; the
/// accent edge is at most 640 px long and sits on the bottom.
pub fn header_geometry(a: RectF) -> HeaderGeometry {
    let line_width = a.w.min(640.0);
    HeaderGeometry {
        wash_x1: a.x + 70.0,
        wash_x2: a.x + 70.0 + a.w.min(520.0f32.min(a.w * 0.6)),
        brand_x1: a.right(),
        brand_x2: a.right() - 300.0,
        glass: with_height(a, a.h * 0.5),
        line_width,
        glow: rect(a.x, a.bottom() - 4.0, line_width, 4.0),
        line: rect(a.x, a.bottom() - 2.0, line_width, 1.5),
        top_highlight_y: a.y as i32,
        bottom_shadow_y: a.bottom() as i32 - 1,
    }
}

/// The well's inner shadows and lip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WellGeometry {
    /// The top shadow: at most 10 px, a third of the height.
    pub shadow_height: f32,
    /// The side shadows: at most 6 px, a tenth of the width.
    pub side_width: f32,
    pub left: RectF,
    pub right: RectF,
    /// The rim, 0.5 px in.
    pub rim: RectF,
    pub bottom_lip_y: i32,
    pub bottom_lip_from: f32,
    pub bottom_lip_to: f32,
}

/// `well` (Glow): the top and side inner shadows, the rim and the bottom lip between the corners.
pub fn well_geometry(a: RectF, corner: f32) -> WellGeometry {
    let shadow_height = 10.0f32.min(a.h * 0.3);
    let side_width = 6.0f32.min(a.w * 0.1);
    let sides = rect(a.x, a.y + corner, side_width, a.h - 2.0 * corner);
    WellGeometry {
        shadow_height,
        side_width,
        left: sides,
        right: rect(a.right() - side_width, sides.y, side_width, sides.h),
        rim: a.reduced(0.5),
        bottom_lip_y: a.bottom() as i32,
        bottom_lip_from: a.x + corner,
        bottom_lip_to: a.right() - corner,
    }
}

/// A button's lit spill, glass or unlit shadow and top highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonGeometry {
    pub lit: bool,
    /// Lit: the light spilling out (4 px, then 2 px).
    pub spill_outer: Option<RectF>,
    pub spill_inner: Option<RectF>,
    /// Lit: the sheen over the top half.
    pub glass: Option<RectF>,
    /// Unlit: the drop shadow.
    pub shadow: Option<RectF>,
    pub rim: RectF,
    /// Unlit: the top highlight line.
    pub highlight_y: Option<i32>,
    pub highlight_from: f32,
    pub highlight_to: f32,
}

/// `button` (Glow): a lit button spills light and has a half-height sheen; an unlit one has a
/// 1.5 px drop shadow and a top highlight between its corners.
pub fn button_geometry(r: RectF, lit: bool, corner: f32) -> ButtonGeometry {
    if lit {
        ButtonGeometry {
            lit,
            spill_outer: Some(r.expanded(4.0)),
            spill_inner: Some(r.expanded(2.0)),
            glass: Some(with_height(r, r.h * 0.5)),
            shadow: None,
            rim: r.reduced(0.5),
            highlight_y: None,
            highlight_from: r.x + corner,
            highlight_to: r.right() - corner,
        }
    } else {
        ButtonGeometry {
            lit,
            spill_outer: None,
            spill_inner: None,
            glass: None,
            shadow: Some(r.translated(0.0, 1.5)),
            rim: r.reduced(0.5),
            highlight_y: Some(r.y as i32 + 1),
            highlight_from: r.x + corner,
            highlight_to: r.right() - corner,
        }
    }
}

/// A switch pill's round radius, spill and knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchGeometry {
    /// Half the height: the pill and its rim are round.
    pub radius: f32,
    /// On: the accent spilling out (3.5 px, then 1.5 px).
    pub spill_outer: Option<RectF>,
    pub spill_inner: Option<RectF>,
    /// The knob, inset 1 px from the end it is at.
    pub knob: RectF,
    pub knob_shadow: RectF,
    pub rim: RectF,
}

/// `switchPill` (Glow): the knob at the right when on, the left when off.
pub fn switch_geometry(b: RectF, on: bool) -> SwitchGeometry {
    let radius = b.h * 0.5;
    let d = b.h - 2.0;
    let cx = if on { b.right() - d * 0.5 - 1.0 } else { b.x + d * 0.5 + 1.0 };
    let cy = b.y + b.h * 0.5;
    let knob = rect(cx - d * 0.5, cy - d * 0.5, d, d);
    SwitchGeometry {
        radius,
        spill_outer: if on { Some(b.expanded(3.5)) } else { None },
        spill_inner: if on { Some(b.expanded(1.5)) } else { None },
        knob,
        knob_shadow: knob.translated(0.0, 1.0),
        rim: b.reduced(0.5),
    }
}

/// A selector plate's shadow, rim and top highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectorGeometry {
    pub shadow: RectF,
    pub rim: RectF,
    pub highlight_y: i32,
    pub highlight_from: f32,
    pub highlight_to: f32,
}

/// `selector` (Glow): as an unlit button, without the lit state.
pub fn selector_geometry(r: RectF, corner: f32) -> SelectorGeometry {
    SelectorGeometry {
        shadow: r.translated(0.0, 1.5),
        rim: r.reduced(0.5),
        highlight_y: r.y as i32 + 1,
        highlight_from: r.x + corner,
        highlight_to: r.right() - corner,
    }
}

/// A glass section's shadows, sheen and tint spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SectionGeometry {
    /// The soft shadow under it (only when effects are not reduced).
    pub shadow: Option<RectF>,
    pub drop: RectF,
    /// The white sheen over the upper part.
    pub sheen_height: f32,
    /// The accent light from above (only with a tint and effects on).
    pub tint_top_height: Option<f32>,
    /// The accent light at the bottom: its height from the bottom.
    pub tint_bottom_height: Option<f32>,
    pub rim: RectF,
    /// The dark lip outside the rim.
    pub outer_rim: RectF,
}

/// `section` (Glow): a shadow 4 px down, a 1.5 px drop, the upper sheen, the accent light from
/// above and below (when `tinted`) and the two rims.
pub fn section_geometry(a: RectF, corner: f32, tinted: bool, reduced: bool) -> SectionGeometry {
    let light = tinted && !reduced;
    SectionGeometry {
        shadow: (!reduced).then(|| a.translated(0.0, 4.0).expanded(1.5)),
        drop: a.translated(0.0, 1.5),
        sheen_height: 54.0f32.min(a.h * 0.5),
        tint_top_height: light.then(|| 140.0f32.min(a.h * 0.8)),
        tint_bottom_height: light.then(|| 60.0f32.min(a.h * 0.4)),
        rim: a.reduced(0.5),
        outer_rim: a.expanded(0.5),
    }
}

/// A section title's LED dot, text and side hairlines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SectionTitleGeometry {
    pub dot_diameter: f32,
    pub dot_centre: (f32, f32),
    pub text: RectF,
    /// The lit hairlines, when there is room.
    pub left_line: Option<RectF>,
    pub right_line: Option<RectF>,
}

/// `sectionTitle` (Glow): the dot and the text centred together, hairlines fading to the edges.
pub fn section_title_geometry(strip: RectF, text_width: f32, font_size: f32) -> SectionTitleGeometry {
    let dot = 4.0f32.max(font_size * 0.5);
    let x0 = strip.x + strip.w * 0.5 - (text_width + dot + 7.0) * 0.5;
    let y = strip.y + strip.h * 0.5 - 0.5;
    let l0 = strip.x + 8.0;
    let l1 = x0 - 7.0;
    let r0 = x0 + dot + text_width + 15.0;
    let r1 = strip.right() - 8.0;
    SectionTitleGeometry {
        dot_diameter: dot,
        dot_centre: (x0 + dot * 0.5, strip.y + strip.h * 0.5),
        text: rect(x0 + dot + 7.0, strip.y, text_width + 6.0, strip.h),
        left_line: (l1 > l0).then(|| rect(l0, y, l1 - l0, 1.0)),
        right_line: (r1 > r0).then(|| rect(r0, y, r1 - r0, 1.0)),
    }
}

/// A floating panel's glow, sheens and rims.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatingPanelGeometry {
    /// The drop shadow's blur and offset (drawn by the host).
    pub shadow_radius: i32,
    pub shadow_offset: (i32, i32),
    /// The edge glow: 4 px out, then 2 px (only when effects are not reduced).
    pub glow_outer: Option<RectF>,
    pub glow_inner: Option<RectF>,
    pub sheen_upper_height: f32,
    pub sheen_lower_height: f32,
    /// The inner rim, 1.5 px in.
    pub rim_inner: RectF,
    /// The edge rim, 0.5 px in.
    pub rim_outer: RectF,
}

/// `floatingPanel` (Glow): two glow rings, two sheens and two rims.
pub fn floating_panel_geometry(r: RectF, reduced: bool) -> FloatingPanelGeometry {
    FloatingPanelGeometry {
        shadow_radius: 24,
        shadow_offset: (0, 8),
        glow_outer: (!reduced).then(|| r.expanded(4.0)),
        glow_inner: (!reduced).then(|| r.expanded(2.0)),
        sheen_upper_height: 50.0f32.min(r.h * 0.5),
        sheen_lower_height: 30.0f32.min(r.h),
        rim_inner: r.reduced(1.5),
        rim_outer: r.reduced(0.5),
    }
}

/// The bottom bar's top line and its highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BottomBarGeometry {
    pub top_line_y: i32,
    pub highlight_y: i32,
}

/// `bottomBar` (Glow): a dark top line with a 1 px highlight under it.
pub fn bottom_bar_geometry(a: RectF) -> BottomBarGeometry {
    BottomBarGeometry { top_line_y: a.y as i32, highlight_y: a.y as i32 + 1 }
}

/// Where the logo's disc sits in the mark picture: centre and radius as fractions of the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogoDisc {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

/// The brand mark's disc, image and small-size choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrandMarkGeometry {
    /// The mark is not drawn under 6 px.
    pub side: f32,
    /// The ring's diameter, and the dark disc under it (1 px wider).
    pub circle: f32,
    pub dark_disc: RectF,
    /// The mark picture's place.
    pub image: RectF,
    /// The resampled picture's size in physical pixels (8..160).
    pub pixel_size: i32,
    /// The small-size form of the mark is used up to 32 physical pixels.
    pub small: bool,
}

/// `brandMark` (Glow): the mark fills the button's circle, its ears limited by the top of the area.
/// `None` when the area is too small.
pub fn brand_mark_geometry(a: RectF, pixel_scale: f32, disc: LogoDisc) -> Option<BrandMarkGeometry> {
    let d = a.w.min(a.h);
    if d < 6.0 {
        return None;
    }
    let c = (a.x + a.w * 0.5, a.y + a.h * 0.5);
    let side = ((d + 3.0) / (2.0 * disc.r)).min((c.1 - a.y) / disc.y);
    let circle = side * 2.0 * disc.r;
    let small = side * pixel_scale <= 32.0;
    let pixel_size = ((side * pixel_scale.max(2.0)).ceil() as i32).clamp(8, 160);
    Some(BrandMarkGeometry {
        side,
        circle,
        dark_disc: rect(c.0 - circle * 0.5 - 1.0, c.1 - circle * 0.5 - 1.0 + 0.8, circle + 2.0, circle + 2.0),
        image: rect(c.0 - disc.x * side, c.1 - disc.y * side, side, side),
        pixel_size,
        small,
    })
}

/// A slider's track, lit part, thumb and LED.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderGeometry {
    /// The track's thickness across.
    pub thick: f32,
    pub track_outer: RectF,
    pub track: RectF,
    pub fill: RectF,
    /// The thumb's centre.
    pub thumb: (f32, f32),
    pub thumb_rect: RectF,
    pub thumb_shadow: RectF,
    pub thumb_highlight_y: i32,
    pub thumb_highlight_from: f32,
    pub thumb_highlight_to: f32,
    pub led: RectF,
    /// The lit part's glow (when enabled, not empty and effects on).
    pub fill_glow: Option<RectF>,
    pub fill_glow_inner: Option<RectF>,
    /// The lit part's white edge (when enabled and not empty).
    pub fill_highlight: Option<RectF>,
    pub led_glow: Option<RectF>,
}

/// `slider` (Glow): the fill from the bottom (or the centre when bipolar) to the value, the
/// thumb at the value, and the LED line on it.
#[allow(clippy::too_many_arguments)]
pub fn slider_geometry(
    t: RectF,
    value: f32,
    vertical: bool,
    bipolar: bool,
    enabled: bool,
    reduced: bool,
    thumb_length: f32,
    thumb_thickness: f32,
) -> SliderGeometry {
    let v = value.clamp(0.0, 1.0);
    let thick = if vertical { t.w } else { t.h };
    let (fill, thumb) = if vertical {
        let y = t.y + t.h - t.h * v;
        let from = if bipolar { t.y + t.h * 0.5 } else { t.y + t.h };
        (rect(t.x, y.min(from), t.w, (from - y).abs()), (t.x + t.w * 0.5, y))
    } else {
        let x = t.x + t.w * v;
        let from = if bipolar { t.x + t.w * 0.5 } else { t.x };
        (rect(x.min(from), t.y, (from - x).abs(), t.h), (x, t.y + t.h * 0.5))
    };
    let empty = fill.w <= 0.0 || fill.h <= 0.0;
    let (tw, th) = if vertical { (thumb_length, thumb_thickness) } else { (thumb_thickness, thumb_length) };
    let tr = rect(thumb.0 - tw * 0.5, thumb.1 - th * 0.5, tw, th);
    let lit = enabled && !empty;
    SliderGeometry {
        thick,
        track_outer: t.expanded(1.5),
        track: t,
        fill,
        thumb,
        thumb_rect: tr,
        thumb_shadow: tr.translated(0.0, 2.0).expanded(0.5),
        thumb_highlight_y: tr.y as i32 + 1,
        thumb_highlight_from: tr.x + 2.0,
        thumb_highlight_to: tr.right() - 2.0,
        led: if vertical {
            rect(tr.x + 3.0, thumb.1 - 1.0, tr.w - 6.0, 2.0)
        } else {
            rect(thumb.0 - 1.0, tr.y + 3.0, 2.0, tr.h - 6.0)
        },
        fill_glow: (lit && !reduced).then(|| fill.expanded(thick * 1.6)),
        fill_glow_inner: (lit && !reduced).then(|| fill.expanded(thick * 0.7)),
        fill_highlight: lit.then(|| {
            if vertical {
                let w = 1.0f32.max(thick * 0.3);
                rect(fill.x + fill.w * 0.5 - thick * 0.15, fill.y, w, fill.h)
            } else {
                let h = 1.0f32.max(thick * 0.3);
                rect(fill.x, fill.y + fill.h * 0.5 - thick * 0.15, fill.w, h)
            }
        }),
        led_glow: (enabled && !reduced).then(|| {
            if vertical {
                rect(tr.x + 4.5, thumb.1 - 2.5, tr.w - 3.0, 5.0)
            } else {
                rect(thumb.0 - 2.5, tr.y + 1.5, 5.0, tr.h - 3.0)
            }
        }),
    }
}

/// The power LED's circle, shadow and highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerLedGeometry {
    pub led: RectF,
    pub shadow: RectF,
    pub highlight: RectF,
    /// The glow's radius when on.
    pub bloom_radius: Option<f32>,
}

/// `powerLed` (Glow): a dark ring, the lit or off gradient, a small top-left highlight and a
/// glow when on.
pub fn power_led_geometry(c: (f32, f32), d: f32, on: bool) -> PowerLedGeometry {
    let led = rect(c.0 - d * 0.5, c.1 - d * 0.5, d, d);
    PowerLedGeometry {
        led,
        shadow: led.expanded(1.2),
        highlight: led.reduced(d * 0.3).translated(-d * 0.1, -d * 0.14),
        bloom_radius: on.then_some(d * 1.9),
    }
}

/// A value plate's shadow and rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValuePlateGeometry {
    pub shadow_height: f32,
    pub shadow: RectF,
    pub rim: RectF,
    pub bottom_line_y: i32,
    pub bottom_line_from: f32,
    pub bottom_line_to: f32,
}

/// `valuePlate` (Glow): an inner shadow at the top, a rim and a lit bottom lip.
pub fn value_plate_geometry(r: RectF, corner: f32) -> ValuePlateGeometry {
    let sh = value_plate_shadow_height(r);
    ValuePlateGeometry {
        shadow_height: sh,
        shadow: rect(r.x, r.y, r.w, sh),
        rim: r.reduced(0.5),
        bottom_line_y: r.bottom() as i32,
        bottom_line_from: r.x + corner,
        bottom_line_to: r.right() - corner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Derived from `headerBar` in `PluginSkin.cpp`.
    #[test]
    fn header_wash_and_accent_edge() {
        let a = rect(10.0, 20.0, 1000.0, 40.0);
        let g = header_geometry(a);
        assert_eq!(g.wash_x1, 80.0);
        assert_eq!(g.wash_x2, 80.0 + 520.0);
        assert_eq!(g.brand_x1, 1010.0);
        assert_eq!(g.brand_x2, 710.0);
        assert_eq!(g.glass, rect(10.0, 20.0, 1000.0, 20.0));
        assert_eq!(g.line_width, 640.0);
        assert_eq!(g.glow, rect(10.0, 56.0, 640.0, 4.0));
        assert_eq!(g.line, rect(10.0, 58.0, 640.0, 1.5));
        assert_eq!((g.top_highlight_y, g.bottom_shadow_y), (20, 59));
        // a narrow header: the wash and the edge shrink with it
        let n = header_geometry(rect(0.0, 0.0, 100.0, 10.0));
        assert_eq!(n.wash_x2, 70.0 + 60.0);
        assert_eq!(n.line_width, 100.0);
        // a fractional position is cut, as the C++ int cast does
        let f = header_geometry(rect(0.0, 1.7, 10.0, 3.6));
        assert_eq!((f.top_highlight_y, f.bottom_shadow_y), (1, 4));
    }

    /// Derived from `well` in `PluginSkin.cpp`.
    #[test]
    fn well_inner_shadows_are_capped() {
        let g = well_geometry(rect(0.0, 0.0, 100.0, 50.0), 8.0);
        assert_eq!(g.shadow_height, 10.0);
        assert_eq!(g.side_width, 6.0);
        assert_eq!(g.left, rect(0.0, 8.0, 6.0, 34.0));
        assert_eq!(g.right, rect(94.0, 8.0, 6.0, 34.0));
        assert_eq!(g.rim, rect(0.5, 0.5, 99.0, 49.0));
        assert_eq!((g.bottom_lip_y, g.bottom_lip_from, g.bottom_lip_to), (50, 8.0, 92.0));
        // a small well: a third of the height, a tenth of the width
        let s = well_geometry(rect(0.0, 0.0, 20.0, 20.0), 2.0);
        assert_eq!((s.shadow_height, s.side_width), (6.0, 2.0));
        assert_eq!(s.left, rect(0.0, 2.0, 2.0, 16.0));
    }

    /// Derived from `button` and `selector` in `PluginSkin.cpp`.
    #[test]
    fn button_geometry_for_lit_and_unlit() {
        let r = rect(10.0, 10.0, 20.0, 20.0);
        let off = button_geometry(r, false, 3.0);
        assert!(!off.lit);
        assert_eq!(off.shadow, Some(rect(10.0, 11.5, 20.0, 20.0)));
        assert_eq!(off.rim, rect(10.5, 10.5, 19.0, 19.0));
        assert_eq!(off.highlight_y, Some(11));
        assert_eq!((off.highlight_from, off.highlight_to), (13.0, 27.0));
        assert_eq!((off.spill_outer, off.spill_inner, off.glass), (None, None, None));
        let on = button_geometry(r, true, 3.0);
        assert!(on.lit);
        assert_eq!(on.spill_outer, Some(rect(6.0, 6.0, 28.0, 28.0)));
        assert_eq!(on.spill_inner, Some(rect(8.0, 8.0, 24.0, 24.0)));
        assert_eq!(on.glass, Some(rect(10.0, 10.0, 20.0, 10.0)));
        assert_eq!((on.shadow, on.highlight_y), (None, None));

        let s = selector_geometry(r, 3.0);
        assert_eq!(s.shadow, rect(10.0, 11.5, 20.0, 20.0));
        assert_eq!(s.rim, rect(10.5, 10.5, 19.0, 19.0));
        assert_eq!((s.highlight_y, s.highlight_from, s.highlight_to), (11, 13.0, 27.0));
    }

    /// Derived from `switchPill` in `PluginSkin.cpp`.
    #[test]
    fn switch_knob_moves_to_its_end() {
        let b = rect(0.0, 0.0, 40.0, 20.0);
        let on = switch_geometry(b, true);
        assert_eq!(on.radius, 10.0);
        assert_eq!(on.knob, rect(21.0, 1.0, 18.0, 18.0));
        assert_eq!(on.knob_shadow, rect(21.0, 2.0, 18.0, 18.0));
        assert_eq!(on.spill_outer, Some(rect(-3.5, -3.5, 47.0, 27.0)));
        assert_eq!(on.spill_inner, Some(rect(-1.5, -1.5, 43.0, 23.0)));
        let off = switch_geometry(b, false);
        assert_eq!(off.knob, rect(1.0, 1.0, 18.0, 18.0));
        assert_eq!((off.spill_outer, off.spill_inner), (None, None));
        assert_eq!(off.rim, rect(0.5, 0.5, 39.0, 19.0));
    }

    /// Derived from `section` and `sectionTitle` in `PluginSkin.cpp`.
    #[test]
    fn section_glass_and_title_lines() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        let s = section_geometry(a, 5.0, true, false);
        assert_eq!(s.shadow, Some(rect(-1.5, 2.5, 103.0, 103.0)));
        assert_eq!(s.drop, rect(0.0, 1.5, 100.0, 100.0));
        assert_eq!(s.sheen_height, 50.0);
        assert_eq!((s.tint_top_height, s.tint_bottom_height), (Some(80.0), Some(40.0)));
        assert_eq!(s.rim, rect(0.5, 0.5, 99.0, 99.0));
        assert_eq!(s.outer_rim, rect(-0.5, -0.5, 101.0, 101.0));
        // reduced: no shadows or tints; an untinted section has no accent light
        let plain = section_geometry(a, 5.0, false, true);
        assert_eq!((plain.shadow, plain.tint_top_height, plain.tint_bottom_height), (None, None, None));

        let t = section_title_geometry(rect(0.0, 0.0, 200.0, 20.0), 50.0, 10.0);
        assert_eq!(t.dot_diameter, 5.0);
        assert_eq!(t.dot_centre, (71.5, 10.0));
        assert_eq!(t.text, rect(81.0, 0.0, 56.0, 20.0));
        assert_eq!(t.left_line, Some(rect(8.0, 9.5, 54.0, 1.0)));
        assert_eq!(t.right_line, Some(rect(139.0, 9.5, 53.0, 1.0)));
        // too narrow for the lines
        let n = section_title_geometry(rect(0.0, 0.0, 20.0, 20.0), 50.0, 10.0);
        assert_eq!((n.left_line, n.right_line), (None, None));
        // the dot is at least 4 px
        assert_eq!(section_title_geometry(rect(0.0, 0.0, 20.0, 20.0), 1.0, 2.0).dot_diameter, 4.0);
    }

    /// Derived from `floatingPanel` and `bottomBar` in `PluginSkin.cpp`.
    #[test]
    fn floating_panel_and_bottom_bar() {
        let f = floating_panel_geometry(rect(0.0, 0.0, 100.0, 100.0), false);
        assert_eq!((f.shadow_radius, f.shadow_offset), (24, (0, 8)));
        assert_eq!(f.glow_outer, Some(rect(-4.0, -4.0, 108.0, 108.0)));
        assert_eq!(f.glow_inner, Some(rect(-2.0, -2.0, 104.0, 104.0)));
        assert_eq!((f.sheen_upper_height, f.sheen_lower_height), (50.0, 30.0));
        assert_eq!(f.rim_inner, rect(1.5, 1.5, 97.0, 97.0));
        assert_eq!(f.rim_outer, rect(0.5, 0.5, 99.0, 99.0));
        let r = floating_panel_geometry(rect(0.0, 0.0, 100.0, 40.0), true);
        assert_eq!((r.glow_outer, r.glow_inner), (None, None));
        assert_eq!((r.sheen_upper_height, r.sheen_lower_height), (20.0, 30.0));

        let b = bottom_bar_geometry(rect(0.0, 7.9, 10.0, 10.0));
        assert_eq!((b.top_line_y, b.highlight_y), (7, 8));
    }

    /// Derived from `brandMark` in `PluginSkin.cpp` (the disc constants are `LogoData.h`'s,
    /// passed in here).
    #[test]
    fn brand_mark_fills_the_button() {
        let disc = LogoDisc { x: 0.5, y: 0.5, r: 0.3594 };
        let g = brand_mark_geometry(rect(0.0, 0.0, 100.0, 100.0), 1.0, disc).unwrap();
        assert_eq!(g.side, 100.0);
        assert!((g.circle - 71.88).abs() < 0.01);
        assert_eq!(g.image, rect(0.0, 0.0, 100.0, 100.0));
        assert!(!g.small);
        assert_eq!(g.pixel_size, 160); // clamped from 200
        assert!((g.dark_disc.x - 13.06).abs() < 0.01);
        assert!((g.dark_disc.y - 13.86).abs() < 0.01);
        // small buttons use the small-size form
        let s = brand_mark_geometry(rect(0.0, 0.0, 20.0, 20.0), 1.0, disc).unwrap();
        assert!(s.small);
        assert_eq!(s.pixel_size, 40);
        // the ears cannot rise above the area's top
        let top = brand_mark_geometry(rect(0.0, 0.0, 100.0, 10.0), 1.0, disc).unwrap();
        assert_eq!(top.side, 10.0);
        // too small to draw
        assert_eq!(brand_mark_geometry(rect(0.0, 0.0, 5.0, 5.0), 1.0, disc), None);
    }

    /// Derived from `slider` in `PluginSkin.cpp`.
    #[test]
    fn slider_fill_thumb_and_led() {
        let t = rect(0.0, 0.0, 10.0, 100.0);
        let s = slider_geometry(t, 0.25, true, false, true, false, 20.0, 8.0);
        assert_eq!(s.thick, 10.0);
        assert_eq!(s.track_outer, rect(-1.5, -1.5, 13.0, 103.0));
        assert_eq!(s.fill, rect(0.0, 75.0, 10.0, 25.0));
        assert_eq!(s.thumb, (5.0, 75.0));
        assert_eq!(s.thumb_rect, rect(-5.0, 71.0, 20.0, 8.0));
        assert_eq!(s.thumb_shadow, rect(-5.5, 72.5, 21.0, 9.0));
        assert_eq!((s.thumb_highlight_y, s.thumb_highlight_from, s.thumb_highlight_to), (72, -3.0, 13.0));
        assert_eq!(s.led, rect(-2.0, 74.0, 14.0, 2.0));
        assert_eq!(s.fill_glow, Some(rect(-16.0, 59.0, 42.0, 57.0)));
        assert_eq!(s.fill_glow_inner, Some(rect(-7.0, 68.0, 24.0, 39.0)));
        assert_eq!(s.fill_highlight, Some(rect(3.5, 75.0, 3.0, 25.0)));
        assert_eq!(s.led_glow, Some(rect(-0.5, 72.5, 17.0, 5.0)));

        // horizontal and bipolar: the fill runs from the centre
        let s = slider_geometry(rect(0.0, 0.0, 100.0, 10.0), 0.25, false, true, true, false, 20.0, 8.0);
        assert_eq!(s.fill, rect(25.0, 0.0, 25.0, 10.0));
        assert_eq!(s.thumb, (25.0, 5.0));
        assert_eq!(s.thumb_rect, rect(21.0, -5.0, 8.0, 20.0));
        assert_eq!(s.thumb_highlight_y, -4);
        assert_eq!(s.led, rect(24.0, -2.0, 2.0, 14.0));
        assert_eq!(s.fill_glow, Some(rect(9.0, -16.0, 57.0, 42.0)));
        assert_eq!(s.fill_highlight, Some(rect(25.0, 3.5, 25.0, 3.0)));
        assert_eq!(s.led_glow, Some(rect(22.5, -3.5, 5.0, 17.0)));

        // at 0 the unipolar fill is empty: no glow, edge or LED glow; disabled also drops the LED glow
        let zero = slider_geometry(t, 0.0, true, false, true, false, 20.0, 8.0);
        assert_eq!((zero.fill_glow, zero.fill_glow_inner, zero.fill_highlight), (None, None, None));
        let off = slider_geometry(t, 0.5, true, false, false, false, 20.0, 8.0);
        assert_eq!(off.led_glow, None);
        let reduced = slider_geometry(t, 0.5, true, false, true, true, 20.0, 8.0);
        assert_eq!((reduced.fill_glow, reduced.fill_glow_inner, reduced.led_glow), (None, None, None));
    }

    /// Derived from `powerLed` and `valuePlate` in `PluginSkin.cpp`.
    #[test]
    fn power_led_and_value_plate() {
        let p = power_led_geometry((10.0, 20.0), 10.0, true);
        assert_eq!(p.led, rect(5.0, 15.0, 10.0, 10.0));
        assert_eq!(p.shadow, rect(3.8, 13.8, 12.4, 12.4));
        assert_eq!(p.highlight, rect(7.0, 16.6, 4.0, 4.0));
        assert_eq!(p.bloom_radius, Some(19.0));
        assert_eq!(power_led_geometry((10.0, 20.0), 10.0, false).bloom_radius, None);

        let v = value_plate_geometry(rect(0.0, 0.0, 100.0, 20.0), 5.0);
        assert_eq!(v.shadow_height, 5.0);
        assert_eq!(v.shadow, rect(0.0, 0.0, 100.0, 5.0));
        assert_eq!(v.rim, rect(0.5, 0.5, 99.0, 19.0));
        assert_eq!((v.bottom_line_y, v.bottom_line_from, v.bottom_line_to), (20, 5.0, 95.0));
    }
}

//! Port of the pure geometry of the knobs in `src/ui/PluginSkin.cpp` (the Glow kit) and
//! `src/ui/PluginStyles.inc` (Neon, Hardware, Vivid). Colours, gradients, caching and the actual
//! stroking are host glue; this module keeps where each ring, cap, pointer and tick goes.

use std::f32::consts::PI;

use crate::picker_view::RectF;
use crate::skin::Style;

/// The value arc starts at 7:30 and sweeps 270° clockwise (radians, 0 = up).
pub const ARC_START: f32 = -PI * 0.75;
pub const ARC_RANGE: f32 = PI * 1.5;

/// The knob cell: the component's box grown by the style's scale, and the value arc it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobCell {
    /// The grown box.
    pub bounds: RectF,
    /// `min(width, height) - 2`, the knob's diameter.
    pub size: f32,
    pub centre: (f32, f32),
    pub small: bool,
    pub bipolar: bool,
    /// The lit arc: from `from` to `to` (a bipolar knob lights from 12 o'clock).
    pub from: f32,
    pub to: f32,
}

/// How much a style grows a knob in its cell (`styles::knobScaleHardware/Vivid`). Themed reads its
/// theme's own `knobScale` (`artkit::knobScale`), so the caller passes that as `grow`.
pub fn knob_grow(style: Style) -> f32 {
    match style {
        Style::Vivid => 1.1,
        Style::Hardware => 1.04,
        _ => 1.0,
    }
}

/// The knob cell for a component box. `None` when the knob is too small to draw (`size <= 4`).
pub fn knob_cell(bounds: RectF, grow: f32, value: f32, bipolar: bool) -> Option<KnobCell> {
    let grown = bounds.with_size_keeping_centre(bounds.w * grow, bounds.h * grow);
    let size = grown.w.min(grown.h) - 2.0;
    if size <= 4.0 {
        return None;
    }
    let (from, to) = value_arc(value, bipolar);
    Some(KnobCell {
        bounds: grown,
        size,
        centre: (grown.x + grown.w * 0.5, grown.y + grown.h * 0.5),
        small: size < 26.0,
        bipolar,
        from,
        to,
    })
}

/// The start and end angle of the lit arc for a value (clamped to 0..1).
pub fn value_arc(value: f32, bipolar: bool) -> (f32, f32) {
    let value = value.clamp(0.0, 1.0);
    let from = if bipolar { ARC_START + ARC_RANGE * 0.5 } else { ARC_START };
    (from, ARC_START + ARC_RANGE * value)
}

/// The point on a circle of `radius` at `angle` around `centre` (the knob's 0 = up convention).
pub fn arc_point(centre: (f32, f32), radius: f32, angle: f32) -> (f32, f32) {
    (centre.0 + radius * angle.sin(), centre.1 - radius * angle.cos())
}

// --- Glow (PluginSkin.cpp) ----------------------------------------------------------------------

/// The Glow knob's rings, cap and pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowKnob {
    pub thickness: f32,
    pub arc_radius: f32,
    pub cap_radius: f32,
    pub pointer_inner: f32,
    pub pointer_outer: f32,
    pub pointer_width: f32,
    /// The cap's face (only when the cap is big enough for one).
    pub face: Option<RectF>,
    /// The bipolar centre dot: (diameter, centre).
    pub centre_mark: Option<(f32, (f32, f32))>,
}

impl GlowKnob {
    pub fn new(cell: &KnobCell) -> Self {
        let size = cell.size;
        let small = cell.small;
        let thickness = (size * 0.085).clamp(2.0, 7.0);
        let arc_radius = size * 0.5 - thickness * if small { 0.6 } else { 0.85 };
        let cap_radius = (arc_radius - thickness * if small { 1.3 } else { 1.25 }).max(2.0);
        let cap = RectF {
            x: cell.centre.0 - cap_radius,
            y: cell.centre.1 - cap_radius,
            w: cap_radius * 2.0,
            h: cap_radius * 2.0,
        };
        let face = if cap_radius > 8.0 { Some(cap.reduced(cap_radius * 0.11)) } else { None };
        let mark = (thickness * 0.5).max(2.0);
        let centre_mark = if cell.bipolar {
            let at = (
                cell.centre.0,
                cell.centre.1 - arc_radius - thickness * if small { 0.9 } else { 1.25 },
            );
            Some((mark, at))
        } else {
            None
        };
        Self {
            thickness,
            arc_radius,
            cap_radius,
            pointer_inner: cap_radius * if cap_radius > 8.0 { 0.32 } else { 0.1 },
            pointer_outer: cap_radius * 0.8,
            pointer_width: (size * 0.055).clamp(1.5, 3.8),
            face,
            centre_mark,
        }
    }

    /// The 11 LED ticks along the track on a big knob: (diameter, centre).
    pub fn ticks(&self, cell: &KnobCell) -> Vec<(f32, (f32, f32))> {
        if cell.size < 56.0 {
            return Vec::new();
        }
        let d = self.thickness * 0.34;
        (0..=10)
            .map(|i| {
                let a = ARC_START + ARC_RANGE * i as f32 / 10.0;
                (d, arc_point(cell.centre, self.arc_radius, a))
            })
            .collect()
    }

    /// The tip of the lit arc.
    pub fn tip(&self, cell: &KnobCell) -> (f32, f32) {
        arc_point(cell.centre, self.arc_radius, cell.to)
    }

    /// The cap's circle.
    pub fn cap(&self, cell: &KnobCell) -> RectF {
        RectF {
            x: cell.centre.0 - self.cap_radius,
            y: cell.centre.1 - self.cap_radius,
            w: self.cap_radius * 2.0,
            h: self.cap_radius * 2.0,
        }
    }

    /// The contact shadow under a big cap.
    pub fn cap_shadow(&self, cell: &KnobCell) -> Option<RectF> {
        if cell.small {
            return None;
        }
        Some(self.cap(cell).expanded(self.cap_radius * 0.3).translated(0.0, self.cap_radius * 0.16))
    }

    /// The fine concentric machining rings' radii on a big cap.
    pub fn machining_radii(&self, cell: &KnobCell, reduced: bool) -> Vec<f32> {
        if cell.small || reduced || self.cap_radius <= 14.0 {
            return Vec::new();
        }
        let step = 1.6f32.max(self.cap_radius * 0.07);
        let mut radii = Vec::new();
        let mut rr = self.cap_radius * 0.25;
        while rr < self.cap_radius * 0.85 {
            radii.push(rr);
            rr += step;
        }
        radii
    }

    /// The halo a dragged knob casts around itself.
    pub fn halo(&self, cell: &KnobCell, active: bool, reduced: bool) -> Option<RectF> {
        if !active || cell.small || reduced {
            return None;
        }
        let size = cell.size;
        let area = RectF {
            x: cell.centre.0 - size * 0.5,
            y: cell.centre.1 - size * 0.5,
            w: size,
            h: size,
        };
        Some(area.expanded(size * 0.16))
    }

    /// The pointer line: from the cap's inner end to its outer end, along the value arc.
    pub fn pointer(&self, cell: &KnobCell) -> ((f32, f32), (f32, f32)) {
        let dir = (cell.to.sin(), -cell.to.cos());
        (
            (cell.centre.0 + dir.0 * self.pointer_inner, cell.centre.1 + dir.1 * self.pointer_inner),
            (cell.centre.0 + dir.0 * self.pointer_outer, cell.centre.1 + dir.1 * self.pointer_outer),
        )
    }

    /// The white-hot dot at the pointer's end: (diameter, centre), when the knob is lit and
    /// enabled and the arc is long enough.
    pub fn hot_tip(&self, cell: &KnobCell, enabled: bool, reduced: bool) -> Option<(f32, (f32, f32))> {
        if !enabled || cell.small || reduced || (cell.to - cell.from).abs() <= 0.02 {
            return None;
        }
        Some((self.thickness * 3.8, self.tip(cell)))
    }
}

// --- Neon (PluginStyles.inc) --------------------------------------------------------------------

/// The Neon knob's segment ring, inner ring, cap and pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NeonKnob {
    pub ring_thickness: f32,
    pub ring_radius: f32,
    /// 0 on a small knob (no segment ring).
    pub segments: i32,
    /// Half the angular width of one segment.
    pub segment_half: f32,
    pub inner_radius: f32,
    pub inner_thickness: f32,
    pub cap_radius: f32,
    pub pointer_inner: f32,
    pub pointer_outer: f32,
    pub pointer_width: f32,
}

impl NeonKnob {
    pub fn new(cell: &KnobCell) -> Self {
        let size = cell.size;
        let small = cell.small;
        let ring_thickness = (size * 0.10).clamp(2.0, 8.0);
        let ring_radius = size * 0.5 - ring_thickness * 0.6;
        let segments = if small { 0 } else { (((size / 3.0) as i32) | 1).clamp(15, 31) };
        let inner_radius = if segments > 0 { ring_radius - ring_thickness * 1.5 } else { size * 0.5 - ring_thickness };
        let inner_thickness = (ring_thickness * 0.55).max(1.5);
        let cap_radius = (inner_radius - inner_thickness * 2.2).max(3.0);
        Self {
            ring_thickness,
            ring_radius,
            segments,
            segment_half: if segments > 0 { ARC_RANGE / segments as f32 * 0.32 } else { 0.0 },
            inner_radius,
            inner_thickness,
            cap_radius,
            pointer_inner: cap_radius * 0.25,
            pointer_outer: cap_radius * 0.85,
            pointer_width: (size * 0.055).clamp(1.5, 4.0),
        }
    }

    /// Whether segment `i` lights for this value.
    pub fn segment_lit(&self, i: i32, cell: &KnobCell, value: f32) -> bool {
        let t = (i as f32 + 0.5) / self.segments as f32;
        let a = ARC_START + ARC_RANGE * t;
        if cell.bipolar {
            a >= cell.from.min(cell.to) && a <= cell.from.max(cell.to)
        } else {
            t <= value.clamp(0.0, 1.0) + 0.0001
        }
    }

    /// Segment `i`'s centre angle.
    pub fn segment_angle(&self, i: i32) -> f32 {
        ARC_START + ARC_RANGE * ((i as f32 + 0.5) / self.segments as f32)
    }
}

// --- Hardware (PluginStyles.inc) ---------------------------------------------------------------

/// The Hardware knob's printed scale, lamp ring, skirt and brushed top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardwareKnob {
    pub outer_radius: f32,
    pub tick_inner: f32,
    pub tick_outer: f32,
    pub lamp_radius: f32,
    pub lamp_thickness: f32,
    pub skirt_radius: f32,
    pub top_radius: f32,
    /// Knurling teeth (0 on a small knob).
    pub teeth: i32,
    pub pointer_width: f32,
    /// Where the pointer's coloured dot sits from the centre.
    pub dot_distance: f32,
}

impl HardwareKnob {
    pub fn new(cell: &KnobCell) -> Self {
        let size = cell.size;
        let small = cell.small;
        let outer_radius = size * 0.5;
        let tick_inner = outer_radius - (size * 0.07).max(2.0);
        let lamp_radius = tick_inner - (size * 0.05).max(2.0);
        let lamp_thickness = (size * 0.04).clamp(1.5, 3.5);
        let skirt_radius = lamp_radius - lamp_thickness * 1.6;
        Self {
            outer_radius,
            tick_inner,
            tick_outer: outer_radius,
            lamp_radius,
            lamp_thickness,
            skirt_radius,
            top_radius: skirt_radius * if small { 0.86 } else { 0.76 },
            teeth: if small { 0 } else { ((skirt_radius * 1.8) as i32).clamp(24, 60) },
            pointer_width: (size * 0.04).clamp(1.4, 3.2),
            dot_distance: skirt_radius * 0.9,
        }
    }

    /// The scale tick `i` (0..=10): (inner radius, outer radius, major).
    pub fn tick(&self, i: i32) -> (f32, f32, bool) {
        let major = i % 5 == 0;
        (if major { self.tick_inner - 1.5 } else { self.tick_inner }, self.tick_outer, major)
    }

    /// The knurling tooth `i`'s inner and outer points (it turns with the value).
    pub fn tooth(&self, i: i32, cell: &KnobCell) -> ((f32, f32), (f32, f32)) {
        let a = std::f32::consts::TAU * i as f32 / self.teeth as f32 + cell.to;
        (
            arc_point(cell.centre, self.skirt_radius * 0.8, a),
            arc_point(cell.centre, self.skirt_radius, a),
        )
    }
}

// --- Vivid (PluginStyles.inc) ------------------------------------------------------------------

/// The Vivid knob's track, flat cap and chunky pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VividKnob {
    pub track_thickness: f32,
    pub track_radius: f32,
    pub cap_radius: f32,
    pub pointer_inner: f32,
    pub pointer_outer: f32,
    pub pointer_width: f32,
}

impl VividKnob {
    pub fn new(cell: &KnobCell) -> Self {
        let size = cell.size;
        let track_thickness = (size * 0.13).clamp(2.5, 11.0);
        let track_radius = size * 0.5 - track_thickness * 0.5;
        let cap_radius = track_radius - track_thickness * if cell.small { 0.9 } else { 0.95 };
        Self {
            track_thickness,
            track_radius,
            cap_radius,
            pointer_inner: cap_radius * 0.3,
            pointer_outer: cap_radius * 0.82,
            pointer_width: (size * 0.085).clamp(2.0, 7.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picker_view::RectF;

    fn cell(size: f32, value: f32, bipolar: bool) -> KnobCell {
        // a square box of `size + 2` at (10, 20) leaves a knob of exactly `size`
        let bounds = RectF { x: 10.0, y: 20.0, w: size + 2.0, h: size + 2.0 };
        knob_cell(bounds, 1.0, value, bipolar).unwrap()
    }

    #[test]
    fn the_arc_is_a_270_degree_sweep_from_7_30() {
        assert_eq!(ARC_START, -0.75 * PI);
        assert_eq!(ARC_RANGE, 1.5 * PI);
        assert_eq!(value_arc(0.0, false), (ARC_START, ARC_START));
        assert_eq!(value_arc(1.0, false), (ARC_START, ARC_START + ARC_RANGE));
        // bipolar lights from 12 o'clock
        assert!(value_arc(0.25, true).0.abs() < 1e-6);
        assert_eq!(value_arc(0.25, true).1, ARC_START + ARC_RANGE * 0.25);
        // clamped
        assert_eq!(value_arc(2.0, false).1, ARC_START + ARC_RANGE);
        // 0 = up: the mid point of the range is straight up
        let p = arc_point((5.0, 5.0), 2.0, 0.0);
        assert!((p.0 - 5.0).abs() < 1e-6);
        assert!((p.1 - 3.0).abs() < 1e-6);
    }

    #[test]
    fn grow_follows_the_style() {
        assert_eq!(knob_grow(Style::Vivid), 1.1);
        assert_eq!(knob_grow(Style::Hardware), 1.04);
        assert_eq!(knob_grow(Style::Glow), 1.0);
        assert_eq!(knob_grow(Style::Neon), 1.0);
        // the grown box stays centred, then 2 px come off the diameter
        let b = RectF { x: 0.0, y: 0.0, w: 102.0, h: 102.0 };
        let c = knob_cell(b, 1.1, 0.0, false).unwrap();
        assert!((c.bounds.x + 5.1).abs() < 1e-4 && (c.bounds.y + 5.1).abs() < 1e-4);
        assert!((c.bounds.w - 112.2).abs() < 1e-4 && (c.bounds.h - 112.2).abs() < 1e-4);
        assert!((c.size - 110.2).abs() < 1e-4);
        // too small to draw
        assert_eq!(knob_cell(RectF { x: 0.0, y: 0.0, w: 6.0, h: 6.0 }, 1.0, 0.0, false), None);
    }

    #[test]
    fn glow_knob_rings_shrink_with_the_knob() {
        let big = GlowKnob::new(&cell(100.0, 0.5, false));
        assert!((big.thickness - 7.0).abs() < 1e-6);
        assert!((big.arc_radius - 44.05).abs() < 1e-4);
        assert!((big.cap_radius - 35.3).abs() < 1e-4);
        assert!((big.pointer_inner - 11.296).abs() < 1e-4);
        assert!((big.pointer_outer - 28.24).abs() < 1e-4);
        assert!((big.pointer_width - 3.8).abs() < 1e-6);
        assert!(big.face.is_some());
        assert_eq!(big.ticks(&cell(100.0, 0.5, false)).len(), 11);
        assert!(big.ticks(&cell(50.0, 0.5, false)).is_empty());

        let small = GlowKnob::new(&cell(20.0, 0.5, false));
        assert!((small.thickness - 2.0).abs() < 1e-6);
        assert!((small.arc_radius - 8.8).abs() < 1e-5);
        assert!((small.cap_radius - 6.2).abs() < 1e-5);
        assert!((small.pointer_inner - 0.62).abs() < 1e-5);
        assert!((small.pointer_outer - 4.96).abs() < 1e-5);
        assert!((small.pointer_width - 1.5).abs() < 1e-6);
        assert!(small.face.is_none());
    }

    #[test]
    fn glow_knob_paint_geometry() {
        let c = cell(100.0, 0.5, false);
        let k = GlowKnob::new(&c);
        let cap = k.cap(&c);
        assert!((cap.x - 25.7).abs() < 1e-4 && (cap.y - 35.7).abs() < 1e-4);
        assert!((cap.w - 70.6).abs() < 1e-4);
        let shadow = k.cap_shadow(&c).unwrap();
        assert!((shadow.x - 15.11).abs() < 1e-3);
        assert!((shadow.y - 30.758).abs() < 1e-3);
        assert!((shadow.w - 91.78).abs() < 1e-3);
        // fine machining rings on a big cap
        let radii = k.machining_radii(&c, false);
        assert_eq!(radii.len(), 9);
        assert!((radii[0] - 8.825).abs() < 1e-4);
        assert!(radii.windows(2).all(|w| w[1] - w[0] > 2.4));
        assert!(k.machining_radii(&c, true).is_empty());
        // a dragged knob's halo
        assert_eq!(k.halo(&c, true, false), Some(RectF { x: -5.0, y: 5.0, w: 132.0, h: 132.0 }));
        assert_eq!(k.halo(&c, false, false), None);
        assert_eq!(k.halo(&c, true, true), None);
        // the pointer at 12 o'clock points up
        let (p1, p2) = k.pointer(&c);
        assert!((p1.0 - 61.0).abs() < 1e-6 && (p2.0 - 61.0).abs() < 1e-6);
        assert!(p1.1 > p2.1);
        // the white-hot tip
        let (d, at) = k.hot_tip(&c, true, false).unwrap();
        assert!((d - 26.6).abs() < 1e-5);
        assert!((at.1 - 26.95).abs() < 1e-4);
        assert_eq!(k.hot_tip(&cell(100.0, 0.0, false), true, false), None);
        assert_eq!(k.hot_tip(&c, false, false), None);
        assert_eq!(k.hot_tip(&c, true, true), None);
        // a small knob has no shadow or machining
        let small = GlowKnob::new(&cell(20.0, 0.5, false));
        assert_eq!(small.cap_shadow(&cell(20.0, 0.5, false)), None);
        assert!(small.machining_radii(&cell(20.0, 0.5, false), false).is_empty());
    }

    #[test]
    fn the_bipolar_centre_mark_sits_above_the_track() {
        let bipolar = GlowKnob::new(&cell(100.0, 0.5, true));
        let (d, at) = bipolar.centre_mark.unwrap();
        assert!((d - 3.5).abs() < 1e-6);
        assert!((at.0 - 61.0).abs() < 1e-6);
        assert!((at.1 - (71.0 - 44.05 - 8.75)).abs() < 1e-4);
        assert_eq!(GlowKnob::new(&cell(100.0, 0.5, false)).centre_mark, None);
    }

    #[test]
    fn neon_ring_segments_and_inner_ring() {
        let c = cell(100.0, 0.5, false);
        let n = NeonKnob::new(&c);
        assert_eq!(n.ring_thickness, 8.0);
        assert!((n.ring_radius - 45.2).abs() < 1e-5);
        assert_eq!(n.segments, 31); // 33 halved to odd, capped
        assert!((n.segment_half - (ARC_RANGE / 31.0 * 0.32)).abs() < 1e-6);
        assert!((n.inner_radius - 33.2).abs() < 1e-5);
        assert!((n.inner_thickness - 4.4).abs() < 1e-6);
        assert!((n.cap_radius - 23.52).abs() < 1e-4);
        assert!((n.pointer_width - 4.0).abs() < 1e-6);

        let small = NeonKnob::new(&cell(26.0, 0.5, false));
        assert_eq!(small.segments, 15); // 9 raised to the floor
        assert!((small.ring_thickness - 2.6).abs() < 1e-6);
        assert!((small.ring_radius - 11.44).abs() < 1e-5);
        assert!((small.inner_radius - 7.54).abs() < 1e-5);
        assert!((small.inner_thickness - 1.5).abs() < 1e-6);

        // the lit test: unipolar follows the value, bipolar the lit span
        let c = cell(100.0, 0.25, false);
        let n = NeonKnob::new(&c);
        let first = n.segment_lit(0, &c, 0.25);
        let mid = n.segment_lit(15, &c, 0.25);
        assert!(first);
        assert!(!mid); // its angle is past the quarter value
        let c = cell(100.0, 0.75, true);
        let n = NeonKnob::new(&c);
        assert!(!n.segment_lit(0, &c, 0.75)); // below 12 o'clock
        assert!(n.segment_lit(22, &c, 0.75)); // t=22.5/31, angle inside the lit span
        assert!(!n.segment_lit(23, &c, 0.75)); // t=23.5/31, angle past the value end
    }

    #[test]
    fn hardware_scale_lamp_and_top() {
        let c = cell(100.0, 0.5, false);
        let h = HardwareKnob::new(&c);
        assert_eq!(h.outer_radius, 50.0);
        assert!((h.tick_inner - 43.0).abs() < 1e-6);
        assert!((h.lamp_radius - 38.0).abs() < 1e-6);
        assert!((h.lamp_thickness - 3.5).abs() < 1e-6);
        assert!((h.skirt_radius - 32.4).abs() < 1e-5);
        assert!((h.top_radius - 24.624).abs() < 1e-4);
        assert_eq!(h.teeth, 58);
        assert!((h.pointer_width - 3.2).abs() < 1e-6);
        assert!((h.dot_distance - 29.16).abs() < 1e-4);
        let (r0, r1, major) = h.tick(0);
        assert_eq!((r0, r1, major), (h.tick_inner - 1.5, h.tick_outer, true));
        assert_eq!(h.tick(5), (h.tick_inner - 1.5, h.tick_outer, true));
        assert_eq!(h.tick(3), (h.tick_inner, h.tick_outer, false));

        let small = HardwareKnob::new(&cell(20.0, 0.5, false));
        assert_eq!(small.teeth, 0);
        assert!((small.lamp_thickness - 1.5).abs() < 1e-6);
        assert!((small.top_radius - 3.096).abs() < 1e-5);
    }

    #[test]
    fn vivid_track_and_cap() {
        let v = VividKnob::new(&cell(100.0, 0.5, false));
        assert!((v.track_thickness - 11.0).abs() < 1e-6);
        assert!((v.track_radius - 44.5).abs() < 1e-5);
        assert!((v.cap_radius - 34.05).abs() < 1e-4);
        assert!((v.pointer_width - 7.0).abs() < 1e-6);
        let v = VividKnob::new(&cell(20.0, 0.5, false));
        assert!((v.track_thickness - 2.6).abs() < 1e-6);
        assert!((v.track_radius - 8.7).abs() < 1e-5);
        assert!((v.cap_radius - 6.36).abs() < 1e-5);
        assert!((v.pointer_width - 2.0).abs() < 1e-6);
    }
}

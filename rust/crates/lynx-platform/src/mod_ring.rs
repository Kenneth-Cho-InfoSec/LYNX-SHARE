//! Port of the pure part of `src/ui/ModRing.{h,cpp}`: the automation target packed in a slider property, the colour of
//! the ring against a knob's accent, the depth drag's value, and the arcs a ring draws as data. Painting is the host.

use crate::theme_look::with_alpha;
use crate::theme_palette::{to_hsv, Hsv};
use lynx_core::song::{AutomationTarget, AutomationTargetKind};

/// The maximum routes a ring shows.
pub const MAX_ROUTES: usize = 4;

/// The kind's stored number (the C++ `(int) kind`) and back.
pub fn kind_index(kind: AutomationTargetKind) -> i32 {
    kind as i32
}

const KINDS: [AutomationTargetKind; 14] = [
    AutomationTargetKind::None,
    AutomationTargetKind::ChannelVolume,
    AutomationTargetKind::ChannelPan,
    AutomationTargetKind::ChannelParam,
    AutomationTargetKind::MixerVolume,
    AutomationTargetKind::MixerPan,
    AutomationTargetKind::EffectParam,
    AutomationTargetKind::Tempo,
    AutomationTargetKind::EffectMix,
    AutomationTargetKind::MixerSend,
    AutomationTargetKind::VcaLevel,
    AutomationTargetKind::ChannelAdjust,
    AutomationTargetKind::Crossfader,
    AutomationTargetKind::ModulatorMacro,
];

pub fn kind_from_index(index: i32) -> AutomationTargetKind {
    KINDS.get(index.max(0) as usize).copied().unwrap_or(AutomationTargetKind::None)
}

/// "kind:index:slot:param" in a component property.
pub fn pack_target(t: &AutomationTarget) -> String {
    format!("{}:{}:{}:{}", kind_index(t.kind), t.index, t.slot, t.param)
}

/// The target in that property; None when it is not four numbers.
pub fn unpack_target(s: &str) -> Option<AutomationTarget> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 4 {
        return None;
    }
    let n = |i: usize| parts[i].parse::<i32>().ok();
    Some(AutomationTarget { kind: kind_from_index(n(0)?), index: n(1)?, slot: n(2)?, param: n(3)? })
}

/// One modulator route as the ring reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub modulator: usize,
    pub target: AutomationTarget,
    pub depth: f32,
    pub unipolar: bool,
}

/// The routes shown on one knob.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ring {
    pub depth: [f32; MAX_ROUTES],
    pub bipolar: [bool; MAX_ROUTES],
    pub count: usize,
    /// the route of the armed modulator among them
    pub armed_route: i32,
}

/// The routes on `target`, in modulator order (one route per modulator, the first to that target).
pub fn ring_for(routes: &[Route], target: AutomationTarget, armed_modulator: i32) -> Option<Ring> {
    if target.kind == AutomationTargetKind::None || routes.is_empty() {
        return None;
    }
    let mut out = Ring { armed_route: -1, ..Ring::default() };
    let mut seen: Vec<usize> = Vec::new();
    for r in routes {
        if out.count >= MAX_ROUTES {
            break;
        }
        if r.target != target || r.depth == 0.0 || seen.contains(&r.modulator) {
            continue;
        }
        seen.push(r.modulator);
        if r.modulator as i32 == armed_modulator {
            out.armed_route = out.count as i32;
        }
        out.depth[out.count] = r.depth;
        out.bipolar[out.count] = !r.unipolar;
        out.count += 1;
    }
    (out.count > 0).then_some(out)
}

/// The automation colour (the default theme's).
pub const COLOUR: u32 = 0xff4cc9c0;

/// The ring's colour against a knob's accent: a light violet when the two hues nearly coincide, else the ring colour.
pub fn colour_against(knob_accent: u32) -> u32 {
    let ring = COLOUR;
    let Hsv { h, s, .. } = to_hsv(knob_accent);
    if ((knob_accent >> 24) & 0xff) == 0 || s < 0.25 {
        return ring;
    }
    let other = to_hsv(ring).h;
    let mut gap = (h - other).abs() / 360.0;
    gap = gap.min(1.0 - gap);
    if gap < 0.12 { 0xffc4a8ff } else { ring }
}

/// A depth drag's new depth: 150 px over the whole -1..1 range, 600 with fine.
pub fn depth_from_drag(start: f32, delta_pixels: f32, fine: bool) -> f32 {
    (start + delta_pixels / if fine { 600.0 } else { 150.0 }).clamp(-1.0, 1.0)
}

/// The default depth of a new route.
pub const ASSIGN_DEPTH: f32 = 0.25;

/// The base a hosted target's new route starts with.
pub fn hosted_base(current_value: f32) -> f32 {
    current_value.clamp(0.0, 1.0)
}

/// One arc of a ring, ready to be stroked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingArc {
    pub route: usize,
    pub radius: f32,
    pub stroke: f32,
    /// 1.0 for the armed route (or when none is armed), else 0.55
    pub alpha: f32,
    /// the main arc: value to value + depth
    pub main: (f32, f32),
    /// a bipolar source's other way, at 45 % alpha
    pub other: Option<(f32, f32)>,
}

fn at(v: f32, start: f32, sweep: f32) -> f32 {
    start + sweep * v.clamp(0.0, 1.0)
}

/// What `draw` strokes for a knob of `size` px: each route a ring just inside the value arc, until they would overlap.
pub fn arcs(ring: &Ring, value: f32, size: f32, start: f32, sweep: f32) -> Vec<RingArc> {
    let mut out = Vec::new();
    if ring.count == 0 || size < 14.0 {
        return out;
    }
    let stroke = (size * 0.065).clamp(1.75, 3.0);
    for k in 0..ring.count.min(MAX_ROUTES) {
        let radius = size * 0.5 - size * 0.09 - stroke * (1.4 + 1.6 * k as f32);
        if radius < stroke * 2.0 {
            break;
        }
        let d = ring.depth[k];
        let armed_one = k as i32 == ring.armed_route;
        out.push(RingArc {
            route: k,
            radius,
            stroke,
            alpha: if armed_one || ring.armed_route < 0 { 1.0 } else { 0.55 },
            main: (at(value, start, sweep), at(value + d, start, sweep)),
            other: ring.bipolar[k].then(|| (at(value, start, sweep), at(value - d, start, sweep))),
        });
    }
    out
}

/// The main arc's colour with its alpha (the dark edge is drawn at the same alpha).
pub fn arc_colour(ring_colour: u32, alpha: f32) -> u32 {
    with_alpha(ring_colour, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, slot: 0, param: 0 }
    }

    #[test]
    fn target_property_round_trip() {
        let t = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 3, slot: 2, param: 7 };
        let packed = pack_target(&t);
        assert_eq!(packed, "6:3:2:7");
        assert_eq!(unpack_target(&packed), Some(t));
        assert_eq!(unpack_target("6:3:2"), None);
        assert_eq!(unpack_target("x:3:2:7"), None);
        assert_eq!(kind_from_index(999), AutomationTargetKind::None);
        for k in KINDS {
            assert_eq!(kind_from_index(kind_index(k)), k);
        }
    }

    #[test]
    fn ring_routes() {
        let t = target(AutomationTargetKind::MixerVolume, 1);
        let other = target(AutomationTargetKind::Tempo, 0);
        assert_eq!(ring_for(&[], t, -1), None);
        assert_eq!(ring_for(&[Route { modulator: 0, target: t, depth: 0.5, unipolar: true }], target(AutomationTargetKind::None, 0), -1), None);
        // zero depths are skipped, one route per modulator, armed route marked
        let routes = [
            Route { modulator: 0, target: t, depth: 0.0, unipolar: true },
            Route { modulator: 1, target: t, depth: 0.25, unipolar: true },
            Route { modulator: 1, target: t, depth: 0.5, unipolar: false },
            Route { modulator: 2, target: other, depth: 0.5, unipolar: false },
            Route { modulator: 3, target: t, depth: -0.5, unipolar: false },
        ];
        let ring = ring_for(&routes, t, 3).unwrap();
        assert_eq!(ring.count, 2);
        assert_eq!(ring.depth[..2], [0.25, -0.5]);
        assert_eq!(ring.bipolar[..2], [false, true]);
        assert_eq!(ring.armed_route, 1);
        // at most four routes
        let many: Vec<Route> = (0..10).map(|i| Route { modulator: i, target: t, depth: 0.1, unipolar: true }).collect();
        assert_eq!(ring_for(&many, t, -1).unwrap().count, 4);
    }

    #[test]
    fn colours_and_depth() {
        // a grey / transparent knob accent keeps the ring colour
        assert_eq!(colour_against(0xff808080), COLOUR);
        assert_eq!(colour_against(0x00808080), COLOUR);
        // the same teal gets the violet
        assert_eq!(colour_against(COLOUR), 0xffc4a8ff);
        // a red accent is far from the teal hue
        assert_eq!(colour_against(0xffff0000), COLOUR);
        assert_eq!(depth_from_drag(0.0, 75.0, false), 0.5);
        assert_eq!(depth_from_drag(0.0, 75.0, true), 0.125);
        assert_eq!(depth_from_drag(0.9, 1000.0, false), 1.0);
        assert_eq!(depth_from_drag(-0.9, -1000.0, false), -1.0);
        assert_eq!(hosted_base(2.0), 1.0);
        assert_eq!(hosted_base(-1.0), 0.0);
    }

    #[test]
    fn arc_layout() {
        let ring = Ring { depth: [0.5, -0.25, 0.0, 0.0], bipolar: [false, true, false, false], count: 2, armed_route: 0 };
        let drawn = arcs(&ring, 0.5, 100.0, -std::f32::consts::PI * 0.75, std::f32::consts::PI * 1.5);
        assert_eq!(drawn.len(), 2);
        assert!((drawn[0].stroke - 3.0).abs() < 1e-6); // 100*0.065 = 6.5 clamped to 3
        assert!(drawn[0].radius > drawn[1].radius);
        assert_eq!(drawn[0].alpha, 1.0);
        assert_eq!(drawn[1].alpha, 0.55);
        assert!(drawn[1].other.is_some());
        assert_eq!(drawn[0].other, None);
        assert!(drawn[0].main.1 > drawn[0].main.0);
        assert!(drawn[1].main.1 < drawn[1].main.0);
        // no armed route: every arc is full
        let unarmed = arcs(&Ring { count: 1, ..ring }, 0.5, 100.0, 0.0, 1.0);
        assert_eq!(unarmed[0].alpha, 1.0);
        // too small, or nothing: no arcs
        assert!(arcs(&ring, 0.5, 13.0, 0.0, 1.0).is_empty());
        assert!(arcs(&Ring::default(), 0.5, 100.0, 0.0, 1.0).is_empty());
        assert_eq!(arc_colour(COLOUR, 0.5) >> 24, 128);
    }
}

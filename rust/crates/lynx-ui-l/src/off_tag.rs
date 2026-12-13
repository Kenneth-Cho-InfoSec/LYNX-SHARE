//! Port of the drawing decisions of `src/ui/PluginOffTag.h`: the geometry of the grey plate's
//! power sign. Filling and stroking it are host glue.

use std::f32::consts::TAU;

/// The gap at the bottom of the power ring, each side of the switch line.
pub const ARC_GAP: f32 = 0.65;
pub const STROKE: f32 = 1.3;

/// Everything the tag draws, in the tag's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagGeometry {
    pub centre: (f32, f32),
    pub radius: f32,
    /// The ring: from here round to `arc_end` (radians, 0 = +x, clockwise on screen).
    pub arc_start: f32,
    pub arc_end: f32,
    pub stroke: f32,
    /// The switch line: (x1, y1) to (x2, y2), above the centre.
    pub line: ((f32, f32), (f32, f32)),
}

impl TagGeometry {
    pub fn for_rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        let centre = (x + w / 2.0, y + h / 2.0 + 0.6);
        let r = w.min(h) * 0.27;
        Self {
            centre,
            radius: r,
            arc_start: ARC_GAP,
            arc_end: TAU - ARC_GAP,
            stroke: STROKE,
            line: ((centre.0, centre.1 - r - 1.2), (centre.0, centre.1 - 0.2)),
        }
    }
}

/// The ring's sweep, in radians.
pub fn arc_sweep(g: &TagGeometry) -> f32 {
    g.arc_end - g.arc_start
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn geometry_follows_the_tag() {
        let g = TagGeometry::for_rect(0.0, 0.0, 20.0, 20.0);
        assert_eq!(g.centre, (10.0, 10.6));
        assert_eq!(g.radius, 5.4);
        assert_eq!(g.stroke, STROKE);
        assert!((arc_sweep(&g) - (TAU - 2.0 * ARC_GAP)).abs() < 1e-6);
        assert!(g.arc_start > 0.0 && g.arc_end < TAU);
        // the switch line is vertical, above the centre, through the ring's gap
        assert_eq!(g.line.0 .0, g.line.1 .0);
        assert_eq!(g.line.0 .1, g.centre.1 - g.radius - 1.2);
        assert_eq!(g.line.1 .1, g.centre.1 - 0.2);
        // a wide tag uses its height
        let w = TagGeometry::for_rect(10.0, 20.0, 40.0, 10.0);
        assert_eq!(w.radius, 2.7);
        assert_eq!(w.centre, (30.0, 25.6));
        assert!(PI > w.arc_start);
    }
}

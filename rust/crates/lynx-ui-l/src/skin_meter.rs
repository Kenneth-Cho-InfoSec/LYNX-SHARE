//! Port of the pure geometry of the meters in `src/ui/PluginSkin.cpp` (the Glow kit): the LED
//! ladder's gaps, the lit part, its glow, the peak tick, the glass and the solid meter. Colours,
//! gradients and stroking are host glue.

use crate::picker_view::RectF;

/// One gap line of the LED ladder: a horizontal line at `at` from `from` to `to`, or a vertical
/// one. The C++ casts the coordinate to int when it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapLine {
    pub at: i32,
    pub from: f32,
    pub to: f32,
}

/// The ladder's gaps every 3 px: from the bottom (or left) up to `up_to`.
pub fn segment_gaps(r: RectF, up_to: RectF, vertical: bool) -> Vec<GapLine> {
    let mut out = Vec::new();
    if vertical {
        let mut y = r.bottom() - 3.0;
        while y > up_to.y {
            out.push(GapLine { at: y as i32, from: r.x, to: r.right() });
            y -= 3.0;
        }
    } else {
        let mut x = r.x + 3.0;
        while x < up_to.right() {
            out.push(GapLine { at: x as i32, from: r.y, to: r.bottom() });
            x += 3.0;
        }
    }
    out
}

/// The lit part of a meter (level clamped to 0..1), or none at 0: from the bottom, or the left.
pub fn meter_lit(r: RectF, level: f32, vertical: bool) -> Option<RectF> {
    let lv = level.clamp(0.0, 1.0);
    if lv <= 0.0 {
        return None;
    }
    Some(if vertical {
        RectF { x: r.x, y: r.bottom() - r.h * lv, w: r.w, h: r.h * lv }
    } else {
        RectF { x: r.x, y: r.y, w: r.w * lv, h: r.h }
    })
}

/// The lit part's glow: 2 px wider across the meter.
pub fn meter_glow(lit: RectF, vertical: bool) -> RectF {
    if vertical {
        RectF { x: lit.x - 2.0, y: lit.y, w: lit.w + 4.0, h: lit.h }
    } else {
        RectF { x: lit.x, y: lit.y - 2.0, w: lit.w, h: lit.h + 4.0 }
    }
}

/// The peak tick (2 px), shown above 0.01: a line across the meter at the peak.
pub fn meter_peak_tick(r: RectF, peak: f32, vertical: bool) -> Option<RectF> {
    let pk = peak.clamp(0.0, 1.0);
    if pk <= 0.01 {
        return None;
    }
    Some(if vertical {
        RectF { x: r.x, y: r.bottom() - r.h * pk - 1.0, w: r.w, h: 2.0 }
    } else {
        RectF { x: r.x + r.w * pk - 1.0, y: r.y, w: 2.0, h: r.h }
    })
}

/// The glass highlight: 40 % of the meter's width (or height, across it).
pub fn meter_glass(r: RectF, vertical: bool) -> RectF {
    if vertical {
        RectF { x: r.x, y: r.y, w: r.w * 0.4, h: r.h }
    } else {
        RectF { x: r.x, y: r.y, w: r.w, h: r.h * 0.4 }
    }
}

/// The lit part of a one-colour meter (`meterSolid`), from the top or the bottom.
pub fn meter_solid_lit(r: RectF, level: f32, from_top: bool) -> Option<RectF> {
    let lv = level.clamp(0.0, 1.0);
    if lv <= 0.0 {
        return None;
    }
    Some(if from_top {
        RectF { x: r.x, y: r.y, w: r.w, h: r.h * lv }
    } else {
        RectF { x: r.x, y: r.bottom() - r.h * lv, w: r.w, h: r.h * lv }
    })
}

/// The value plate's inner shadow height: a third of it, at most 5 px.
pub fn value_plate_shadow_height(r: RectF) -> f32 {
    (r.h * 0.35).min(5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
        RectF { x, y, w, h }
    }

    /// Derived from `segmentGaps` in `PluginSkin.cpp`.
    #[test]
    fn led_gaps_run_every_three_pixels() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        let vertical = segment_gaps(r, r, true);
        assert_eq!(vertical.iter().map(|l| l.at).collect::<Vec<_>>(), vec![7, 4, 1]);
        assert!(vertical.iter().all(|l| l.from == 0.0 && l.to == 10.0));
        let horizontal = segment_gaps(r, r, false);
        assert_eq!(horizontal.iter().map(|l| l.at).collect::<Vec<_>>(), vec![3, 6, 9]);
        assert!(horizontal.iter().all(|l| l.from == 0.0 && l.to == 10.0));
        // only up to the lit part
        assert_eq!(segment_gaps(r, rect(0.0, 5.0, 0.0, 0.0), true).len(), 1);
        assert_eq!(segment_gaps(r, rect(0.0, 0.0, 7.0, 0.0), false).len(), 2);
        // the coordinate is the C++ int cast
        let at = segment_gaps(rect(0.0, 0.0, 4.0, 4.0), rect(0.0, 0.0, 0.0, 0.0), true);
        assert_eq!(at.iter().map(|l| l.at).collect::<Vec<_>>(), vec![1]);
    }

    /// Derived from `meter` / `meterSolid` in `PluginSkin.cpp`.
    #[test]
    fn meters_light_from_their_edge() {
        let r = rect(0.0, 0.0, 10.0, 100.0);
        assert_eq!(meter_lit(r, 0.0, true), None);
        assert_eq!(meter_lit(r, 0.5, true), Some(rect(0.0, 50.0, 10.0, 50.0)));
        assert_eq!(meter_lit(r, 0.5, false), Some(rect(0.0, 0.0, 5.0, 100.0)));
        assert_eq!(meter_lit(r, 2.0, true), Some(rect(0.0, 0.0, 10.0, 100.0)));
        assert_eq!(meter_lit(r, -1.0, true), None);
        let lit = meter_lit(r, 0.5, true).unwrap();
        assert_eq!(meter_glow(lit, true), rect(-2.0, 50.0, 14.0, 50.0));
        assert_eq!(meter_glow(lit, false), rect(0.0, 48.0, 10.0, 54.0));
        // the peak tick: none under 1 %, else a 2 px line at the peak
        assert_eq!(meter_peak_tick(r, 0.01, true), None);
        assert_eq!(meter_peak_tick(r, 0.5, true), Some(rect(0.0, 49.0, 10.0, 2.0)));
        assert_eq!(meter_peak_tick(r, 0.5, false), Some(rect(4.0, 0.0, 2.0, 100.0)));
        assert_eq!(meter_peak_tick(r, 9.0, true), Some(rect(0.0, -1.0, 10.0, 2.0)));
        // the glass follows the meter
        assert_eq!(meter_glass(r, true), rect(0.0, 0.0, 4.0, 100.0));
        assert_eq!(meter_glass(r, false), rect(0.0, 0.0, 10.0, 40.0));
        // the one-colour meter: from the top or the bottom
        assert_eq!(meter_solid_lit(r, 0.25, true), Some(rect(0.0, 0.0, 10.0, 25.0)));
        assert_eq!(meter_solid_lit(r, 0.25, false), Some(rect(0.0, 75.0, 10.0, 25.0)));
        assert_eq!(meter_solid_lit(r, 0.0, false), None);
    }

    /// Derived from `valuePlate`'s shadow in `PluginSkin.cpp`.
    #[test]
    fn value_plate_shadow_is_capped() {
        assert_eq!(value_plate_shadow_height(rect(0.0, 0.0, 10.0, 100.0)), 5.0);
        assert_eq!(value_plate_shadow_height(rect(0.0, 0.0, 10.0, 10.0)), 3.5);
        assert_eq!(value_plate_shadow_height(rect(0.0, 0.0, 10.0, 0.0)), 0.0);
    }
}

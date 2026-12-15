//! Port of the pure geometry of the canvas, backdrop and bloom in `src/ui/PluginSkin.cpp`
//! (the Glow kit). Colours, gradients, image caching and drawing are host glue.

use crate::picker_view::RectF;

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

/// Which colour an aurora blob uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobColour {
    Accent,
    /// The accent with its hue turned (`second_hue_shift`).
    Second,
    Crimson,
}

/// One aurora blob of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blob {
    /// Its centre as a fraction of the canvas.
    pub fx: f32,
    pub fy: f32,
    pub radius: f32,
    pub alpha: f32,
    pub colour: BlobColour,
}

/// The canvas's aurora, grain and vignette.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasGeometry {
    /// The larger side: every radius is a fraction of it.
    pub big: f32,
    pub blobs: Vec<Blob>,
    pub has_grain: bool,
    /// The hue shift of the second blob: warmer for the crimson accent, cooler otherwise.
    pub second_hue_shift: f32,
    pub vignette_centre: (f32, f32),
    pub vignette_radius: f32,
}

/// `drawCanvas` (Glow): four aurora blobs (none with reduced effects), a grain tile and a
/// vignette out to 0.72 of the larger side. A display canvas is a little dimmer.
pub fn canvas_geometry(a: RectF, display: bool, reduced: bool, accent_is_crimson: bool) -> CanvasGeometry {
    let big = a.w.max(a.h);
    let mut blobs = Vec::new();
    if !reduced {
        blobs.push(Blob {
            fx: 0.24,
            fy: if display { 0.0 } else { 0.06 },
            radius: big * 0.62,
            alpha: if display { 0.26 } else { 0.32 },
            colour: BlobColour::Accent,
        });
        blobs.push(Blob {
            fx: 0.86,
            fy: if display { 0.15 } else { 0.22 },
            radius: big * 0.42,
            alpha: if display { 0.12 } else { 0.17 },
            colour: BlobColour::Second,
        });
        blobs.push(Blob { fx: 0.95, fy: 1.05, radius: big * 0.42, alpha: 0.12, colour: BlobColour::Crimson });
        blobs.push(Blob { fx: 0.05, fy: 1.0, radius: big * 0.32, alpha: 0.06, colour: BlobColour::Accent });
    }
    CanvasGeometry {
        big,
        blobs,
        has_grain: !reduced,
        second_hue_shift: if accent_is_crimson { 0.07 } else { -0.09 },
        vignette_centre: (a.x + a.w * 0.5, a.y + a.h * 0.5),
        vignette_radius: big * 0.72,
    }
}

/// The bloom sprite's place and gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BloomGeometry {
    pub visible: bool,
    /// The cached sprite's alpha level, 1..64.
    pub level: i32,
    /// The gradient's centre and outer radius in the 96 px sprite.
    pub gradient_centre: (f32, f32),
    pub gradient_radius: f32,
    /// The alpha at the 0.45 stop.
    pub mid_alpha: f32,
    /// Where the sprite is drawn.
    pub sprite: RectF,
}

/// `bloom`: a radial glow, its alpha quantised to 64 cached levels. Nothing is drawn with
/// reduced effects, without a radius, or for a nearly invisible alpha.
pub fn bloom_geometry(c: (f32, f32), radius: f32, alpha: f32, reduced: bool) -> BloomGeometry {
    let hidden = BloomGeometry {
        visible: false,
        level: 0,
        gradient_centre: (48.0, 48.0),
        gradient_radius: 48.0,
        mid_alpha: 0.0,
        sprite: rect(c.0 - radius, c.1 - radius, radius * 2.0, radius * 2.0),
    };
    if reduced || radius <= 0.5 || alpha <= 0.002 {
        return hidden;
    }
    let level = ((alpha * 64.0).round() as i32).clamp(1, 64);
    let a = level as f32 / 64.0;
    BloomGeometry {
        visible: true,
        level,
        gradient_centre: (48.0, 48.0),
        gradient_radius: 48.0,
        mid_alpha: a * 0.42,
        sprite: rect(c.0 - radius, c.1 - radius, radius * 2.0, radius * 2.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Derived from `drawCanvas` in `PluginSkin.cpp`.
    #[test]
    fn canvas_aurora_and_vignette() {
        let a = rect(0.0, 0.0, 100.0, 200.0);
        let c = canvas_geometry(a, true, false, false);
        assert_eq!(c.big, 200.0);
        assert_eq!(c.blobs.len(), 4);
        assert_eq!(c.blobs[0], Blob { fx: 0.24, fy: 0.0, radius: 124.0, alpha: 0.26, colour: BlobColour::Accent });
        assert_eq!(c.blobs[1].radius, 84.0);
        assert_eq!((c.blobs[1].fy, c.blobs[1].alpha), (0.15, 0.12));
        assert_eq!(c.blobs[2].colour, BlobColour::Crimson);
        assert_eq!((c.blobs[2].fy, c.blobs[2].radius), (1.05, 84.0));
        assert_eq!(c.blobs[3].radius, 64.0);
        assert!(c.has_grain);
        assert_eq!(c.second_hue_shift, -0.09);
        assert_eq!(c.vignette_centre, (50.0, 100.0));
        assert_eq!(c.vignette_radius, 144.0);
        // the editor canvas is stronger than the display one
        let editor = canvas_geometry(a, false, false, true);
        assert_eq!((editor.blobs[0].fy, editor.blobs[0].alpha), (0.06, 0.32));
        assert_eq!((editor.blobs[1].fy, editor.blobs[1].alpha), (0.22, 0.17));
        assert_eq!(editor.second_hue_shift, 0.07);
        // reduced: no aurora, no grain, the vignette stays
        let plain = canvas_geometry(a, true, true, false);
        assert!(plain.blobs.is_empty() && !plain.has_grain);
        assert_eq!(plain.vignette_radius, 144.0);
    }

    /// Derived from `bloom` in `PluginSkin.cpp`.
    #[test]
    fn bloom_quantises_its_alpha() {
        let b = bloom_geometry((10.0, 20.0), 10.0, 0.5, false);
        assert!(b.visible);
        assert_eq!(b.level, 32);
        assert_eq!(b.sprite, rect(0.0, 10.0, 20.0, 20.0));
        assert_eq!((b.gradient_centre, b.gradient_radius), ((48.0, 48.0), 48.0));
        assert!((b.mid_alpha - 0.21).abs() < 1e-6);
        // the alpha is clamped to the 64 levels
        assert_eq!(bloom_geometry((0.0, 0.0), 5.0, 2.0, false).level, 64);
        assert_eq!(bloom_geometry((0.0, 0.0), 5.0, 0.01, false).level, 1);
        // nothing to draw
        assert!(!bloom_geometry((0.0, 0.0), 0.5, 0.5, false).visible); // radius <= 0.5
        assert!(!bloom_geometry((0.0, 0.0), 5.0, 0.002, false).visible);
        assert!(!bloom_geometry((0.0, 0.0), 5.0, 0.5, true).visible);
        // the hidden sprite still has its place
        assert_eq!(bloom_geometry((10.0, 20.0), 10.0, 0.5, true).sprite, rect(0.0, 10.0, 20.0, 20.0));
    }
}

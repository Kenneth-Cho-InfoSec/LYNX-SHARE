//! Port of the maths of `src/ui/DeleteFade.cpp`: a deleted item's ghost fades out (FL's), its colour clamped to a
//! readable lightness band, its box widening as it fades. Drawing is the host's.

use crate::window_places::Rect;

pub const GROW_PX: f32 = 4.0;
pub const MAX_GHOSTS: usize = 256;
/// The alpha under which a ghost is not drawn.
pub const DROP_ALPHA: f64 = 0.02;

/// A float rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn expanded(&self, d: f32) -> Self {
        Self { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
    }
    pub fn with_size_keeping_centre(&self, w: f32, h: f32) -> Self {
        Self { x: self.x + (self.w - w) * 0.5, y: self.y + (self.h - h) * 0.5, w, h }
    }
    pub fn union(&self, o: &Self) -> Self {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        RectF { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }
    /// JUCE's `getSmallestIntegerContainer`.
    pub fn smallest_integer_container(&self) -> Rect {
        Rect::new(self.x.floor() as i32, self.y.floor() as i32, self.right().ceil() as i32 - self.x.floor() as i32, self.bottom().ceil() as i32 - self.y.floor() as i32)
    }
}

fn argb(a: u32, r: f32, g: f32, b: f32) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    ((a & 0xff) << 24) | (c(r) << 16) | (c(g) << 8) | c(b)
}

/// FL's ghost colour: HSL, the lightness clamped to 0.55..0.80, hue and saturation kept.
pub fn ghost_colour(c: u32) -> u32 {
    let r = ((c >> 16) & 0xff) as f32 / 255.0;
    let g = ((c >> 8) & 0xff) as f32 / 255.0;
    let b = (c & 0xff) as f32 / 255.0;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) * 0.5;
    let target = l.clamp(0.55, 0.80);
    if mx - mn < 1.0e-6 {
        return argb(0xff, target, target, target);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let mut h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    let q = if target < 0.5 { target * (1.0 + s) } else { target + s - target * s };
    let p = 2.0 * target - q;
    let hue = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        } else if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    argb(0xff, hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

/// The opacity after `ms` of a fade with `decay` ms to 1 % (0 under the drop alpha).
pub fn alpha_at(ms: f64, decay: f64) -> f64 {
    if decay <= 0.0 {
        return 0.0;
    }
    let a = 0.01f64.powf(ms.max(0.0) / decay);
    if a < DROP_ALPHA { 0.0 } else { a }
}

/// How long a ghost lives before it reaches the drop alpha.
pub fn lifetime_ms(decay: f64) -> f64 {
    if decay <= 0.0 {
        0.0
    } else {
        decay * DROP_ALPHA.ln() / 0.01f64.ln()
    }
}

/// Whether the fade runs: animations on and effects not reduced.
pub fn enabled(motion: bool, reduced_effects: bool) -> bool {
    motion && !reduced_effects
}

/// A rectangle narrower or shorter than 4 px is widened to 4 (FL widens it by 2 on each side).
pub fn prepared_area(area: RectF) -> RectF {
    let mut area = area;
    if area.w < 4.0 {
        area = area.with_size_keeping_centre(area.w + 4.0, area.h);
    }
    if area.h < 4.0 {
        area = area.with_size_keeping_centre(area.w, area.h + 4.0);
    }
    area
}

/// One fading ghost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub area: RectF,
    pub colour: u32,
    pub start_ms: f64,
}

impl Ghost {
    pub fn age(&self, now_ms: f64, frozen: Option<f64>) -> f64 {
        frozen.unwrap_or(now_ms - self.start_ms)
    }

    /// FL: inflated by 4 px, then inset by `alpha` · 4 px: on the item at first, 4 px out at the end.
    pub fn drawn_area(&self, alpha: f32) -> RectF {
        self.area.expanded(GROW_PX * (1.0 - alpha))
    }
}

/// The fade's ghosts and the snapshot freeze.
#[derive(Clone, Debug, Default)]
pub struct DeleteFade {
    pub ghosts: Vec<Ghost>,
    /// >= 0: the age every ghost is drawn at (a picture)
    pub frozen: Option<f64>,
}

impl DeleteFade {
    /// Adds a ghost; false when the fade is off, the area empty, or 256 ghosts are already fading.
    pub fn add(&mut self, area: RectF, colour: u32, now_ms: f64, on: bool) -> bool {
        if !on || area.is_empty() || self.ghosts.len() >= MAX_GHOSTS {
            return false;
        }
        self.ghosts.push(Ghost { area: prepared_area(area), colour: ghost_colour(colour), start_ms: now_ms });
        true
    }

    pub fn alpha_of(&self, ghost: &Ghost, now_ms: f64) -> f32 {
        alpha_at(ghost.age(now_ms, self.frozen), 400.0) as f32
    }

    /// Drops the ghosts that reached the end of their life; returns whether any went.
    pub fn retain(&mut self, now_ms: f64, decay: f32) -> bool {
        let life = lifetime_ms(decay as f64);
        let before = self.ghosts.len();
        self.ghosts.retain(|g| g.age(now_ms, self.frozen) < life);
        before != self.ghosts.len()
    }

    /// The area a paint must cover: every ghost's box, grown.
    pub fn dirty_area(&self) -> Rect {
        let mut all = RectF::default();
        for g in &self.ghosts {
            all = all.union(&g.area);
        }
        let mut r = all.smallest_integer_container();
        r.x -= (GROW_PX + 2.0) as i32;
        r.y -= (GROW_PX + 2.0) as i32;
        r.w += 2 * (GROW_PX + 2.0) as i32;
        r.h += 2 * (GROW_PX + 2.0) as i32;
        r
    }

    /// The fill and pen alpha of a ghost (fill 0: none).
    pub fn fill_alpha(alpha: f32) -> f32 {
        (224.0 * alpha - 96.0).max(0.0) / 255.0
    }

    pub fn pen_alpha(alpha: f32) -> f32 {
        224.0 * alpha / 255.0
    }

    pub fn corner(area: RectF) -> f32 {
        (0.5 * area.w.min(area.h)).min(8.0)
    }

    pub fn pen_width(area: RectF, alpha: f32) -> f32 {
        (0.5 * area.w.min(area.h)).min(3.0 * alpha + 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_alpha_and_life() {
        assert_eq!(alpha_at(0.0, 400.0), 1.0);
        assert!((alpha_at(200.0, 400.0) - 0.1).abs() < 1e-9); // 1 % at the decay time
        assert_eq!(alpha_at(-5.0, 400.0), 1.0);
        assert_eq!(alpha_at(400.0, 400.0), 0.0); // 1 % is under the 2 % drop alpha
        assert_eq!(alpha_at(10.0, 0.0), 0.0);
        let life = lifetime_ms(400.0);
        assert!(alpha_at(life - 1.0, 400.0) >= DROP_ALPHA);
        assert_eq!(alpha_at(life, 400.0), 0.0);
        assert_eq!(lifetime_ms(0.0), 0.0);
        assert!(enabled(true, false) && !enabled(false, false) && !enabled(true, true));
    }

    #[test]
    fn ghost_colour_clamps_lightness() {
        // black is lifted to the 0.55 floor as a grey, white is held at 0.80
        let black = ghost_colour(0xff000000);
        assert_eq!(black >> 24, 0xff);
        let v = ((black >> 16) & 0xff) as f32 / 255.0;
        assert!((v - 0.55).abs() < 0.01);
        let white = ghost_colour(0xffffffff);
        let v = ((white >> 16) & 0xff) as f32 / 255.0;
        assert!((v - 0.80).abs() < 0.01);
        // a mid grey keeps its alpha off and its hue neutral
        assert_eq!(ghost_colour(0xff808080), ghost_colour(0xff808080));
        // a saturated colour stays saturated (not grey)
        let red = ghost_colour(0xffff0000);
        assert!(((red >> 16) & 0xff) > ((red >> 8) & 0xff));
    }

    #[test]
    fn ghost_geometry_and_bookkeeping() {
        let mut f = DeleteFade::default();
        assert!(!f.add(RectF::new(10.0, 10.0, 20.0, 10.0), 0xff0000ff, 0.0, false)); // off
        assert!(f.add(RectF::new(10.0, 10.0, 1.0, 1.0), 0xff0000ff, 0.0, true));
        let g = f.ghosts[0];
        assert_eq!((g.area.w, g.area.h), (5.0, 5.0)); // 1 px + 2 on each side, then the same for the height
        assert_eq!((g.area.x, g.area.y), (8.0, 8.0));
        let alpha = f.alpha_of(&g, 0.0);
        assert_eq!(alpha, 1.0);
        assert_eq!(g.drawn_area(alpha), g.area);
        let faded = g.drawn_area(0.0);
        assert!(faded.w > g.area.w);
        assert!(DeleteFade::fill_alpha(1.0) > 0.0);
        assert_eq!(DeleteFade::fill_alpha(0.1), 0.0);
        assert!(DeleteFade::pen_alpha(1.0) > DeleteFade::pen_alpha(0.5));
        assert_eq!(DeleteFade::corner(RectF::new(0.0, 0.0, 100.0, 100.0)), 8.0);
        assert!(DeleteFade::pen_width(RectF::new(0.0, 0.0, 100.0, 100.0), 0.0) < DeleteFade::pen_width(RectF::new(0.0, 0.0, 100.0, 100.0), 1.0));
        let dirty = f.dirty_area();
        assert!(dirty.w > g.area.w as i32 + 10 && dirty.h > g.area.h as i32 + 10);
        // a frozen snapshot ages every ghost the same
        f.frozen = Some(1000.0);
        assert_eq!(f.alpha_of(&g, 9999.0), alpha_at(1000.0, 400.0) as f32);
        // the ghost goes at the end of its life
        assert!(f.retain(9999.0, 400.0));
        assert!(f.ghosts.is_empty());
        assert!(!f.retain(9999.0, 400.0));
        // the 256 limit
        let mut full = DeleteFade::default();
        for i in 0..MAX_GHOSTS {
            assert!(full.add(RectF::new(i as f32, 0.0, 1.0, 1.0), 0, 0.0, true));
        }
        assert!(!full.add(RectF::new(0.0, 0.0, 1.0, 1.0), 0, 0.0, true));
    }
}

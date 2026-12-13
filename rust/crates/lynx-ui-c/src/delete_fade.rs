//! Port of `src/ui/DeleteFade.cpp`: the ghost a deleted clip or note leaves behind. Pure logic/model:
//! ghost colour (HSL lightness held in 0.55..0.80), the opacity curve, the grow/shrink geometry, the
//! add/clear/freeze/tick state machine, and the draw commands. Painting/timing is host glue.

use crate::render::{Paint, Rect};

pub const PLAYLIST_MS: f64 = 1000.0;
pub const PIANO_ROLL_MS: f64 = 500.0;
pub const DROP_ALPHA: f64 = 0.025;
pub const GROW_PX: f32 = 4.0;
pub const MAX_GHOSTS: usize = 256;

/// Float rectangle for the fade geometry (the C++ code works in float pixels).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    pub fn expanded(&self, d: f32) -> Self {
        Self::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }

    pub fn reduced(&self, d: f32) -> Self {
        Self::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }

    pub fn with_size_keeping_centre(&self, w: f32, h: f32) -> Self {
        Self::new(self.x + (self.w - w) * 0.5, self.y + (self.h - h) * 0.5, w, h)
    }

    pub fn union(&self, other: RectF) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return *self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let r = (self.x + self.w).max(other.x + other.w);
        let b = (self.y + self.h).max(other.y + other.h);
        Self::new(x, y, r - x, b - y)
    }

    pub fn to_rect(&self) -> Rect {
        let x = self.x.floor() as i32;
        let y = self.y.floor() as i32;
        let r = (self.x + self.w).ceil() as i32;
        let b = (self.y + self.h).ceil() as i32;
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub area: RectF,
    /// 0xAARRGGBB, alpha forced to 0xFF by ghost_colour.
    pub colour: u32,
    /// start time in ms (monotonic, as supplied by the host).
    pub start_ms: f64,
}

/// What the host needs to draw for one ghost this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostDraw {
    pub area: RectF,
    pub corner: f32,
    pub fill_argb: Option<u32>,
    pub stroke_argb: u32,
    pub stroke_width: f32,
}

#[derive(Clone, Debug)]
pub struct DeleteFade {
    decay_ms: f64,
    ghosts: Vec<Ghost>,
    /// < 0 means live (use now_ms passed to queries); >= 0 means frozen at this age.
    frozen_age_ms: f64,
}

impl DeleteFade {
    pub fn new(decay_ms: f64) -> Self {
        Self { decay_ms, ghosts: Vec::new(), frozen_age_ms: -1.0 }
    }

    pub fn playlist() -> Self { Self::new(PLAYLIST_MS) }
    pub fn piano_roll() -> Self { Self::new(PIANO_ROLL_MS) }

    pub fn decay_ms(&self) -> f64 { self.decay_ms }
    pub fn ghosts(&self) -> &[Ghost] { &self.ghosts }
    pub fn count(&self) -> usize { self.ghosts.len() }
    pub fn active(&self) -> bool { !self.ghosts.is_empty() }
    pub fn is_frozen(&self) -> bool { self.frozen_age_ms >= 0.0 }

    /// Whether a deletion fades now (Animations on, Reduced effects off).
    pub fn enabled(animations_enabled: bool, reduced_effects: bool) -> bool {
        animations_enabled && !reduced_effects
    }

    /// FL's ghost colour: `c` (0xAARRGGBB) with its HSL lightness held in 0.55..0.80.
    pub fn ghost_colour(argb: u32) -> u32 {
        let r = ((argb >> 16) & 0xff) as f32 / 255.0;
        let g = ((argb >> 8) & 0xff) as f32 / 255.0;
        let b = (argb & 0xff) as f32 / 255.0;
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let l = (mx + mn) * 0.5;
        let target = l.clamp(0.55, 0.80);
        let (nr, ng, nb) = if mx - mn < 1.0e-6 {
            (target, target, target)
        } else {
            let d = mx - mn;
            let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
            let mut h = if (mx - r).abs() < f32::EPSILON {
                (g - b) / d + if g < b { 6.0 } else { 0.0 }
            } else if (mx - g).abs() < f32::EPSILON {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            h /= 6.0;
            let q = if target < 0.5 { target * (1.0 + s) } else { target + s - target * s };
            let p = 2.0 * target - q;
            let hue = |mut t: f32| -> f32 {
                if t < 0.0 { t += 1.0; }
                if t > 1.0 { t -= 1.0; }
                if t < 1.0 / 6.0 { p + (q - p) * 6.0 * t }
                else if t < 0.5 { q }
                else if t < 2.0 / 3.0 { p + (q - p) * (2.0 / 3.0 - t) * 6.0 }
                else { p }
            };
            (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
        };
        let to8 = |v: f32| -> u32 { (v.clamp(0.0, 1.0) * 255.0).round() as u32 };
        0xff00_0000 | (to8(nr) << 16) | (to8(ng) << 8) | to8(nb)
    }

    /// The ghost's opacity at `ms` after the deletion (0 once it is gone).
    pub fn alpha_at(&self, ms: f64) -> f64 {
        if self.decay_ms <= 0.0 {
            return 0.0;
        }
        let a = 0.01_f64.powf(ms.max(0.0) / self.decay_ms);
        if a < DROP_ALPHA { 0.0 } else { a }
    }

    /// How long a ghost lasts (until its opacity drops below DROP_ALPHA).
    pub fn lifetime_ms(&self) -> f64 {
        if self.decay_ms <= 0.0 {
            return 0.0;
        }
        self.decay_ms * DROP_ALPHA.ln() / 0.01_f64.ln()
    }

    /// Add a deleted item's area and colour. `animations_enabled`/`reduced_effects`/`owner_showing`
    /// mirror the C++ guards. Returns the dirty area to repaint, if any was added.
    pub fn add(
        &mut self,
        mut area: RectF,
        colour_argb: u32,
        start_ms: f64,
        animations_enabled: bool,
        reduced_effects: bool,
        owner_showing: bool,
    ) -> Option<Rect> {
        if !Self::enabled(animations_enabled, reduced_effects) || area.is_empty()
            || (!owner_showing && self.frozen_age_ms < 0.0)
        {
            return None;
        }
        if self.ghosts.len() >= MAX_GHOSTS {
            return None;
        }
        // FL widens a rectangle narrower than 2u by u on each side (u ≈ 2 px)
        if area.w < 4.0 {
            area = area.with_size_keeping_centre(area.w + 4.0, area.h);
        }
        if area.h < 4.0 {
            area = area.with_size_keeping_centre(area.w, area.h + 4.0);
        }
        self.ghosts.push(Ghost { area, colour: Self::ghost_colour(colour_argb), start_ms });
        Some(self.dirty_area())
    }

    fn age_of(&self, ghost: &Ghost, now_ms: f64) -> f64 {
        if self.frozen_age_ms >= 0.0 { self.frozen_age_ms } else { now_ms - ghost.start_ms }
    }

    /// The draw commands for all visible ghosts at `now_ms`.
    pub fn draws(&self, now_ms: f64) -> Vec<GhostDraw> {
        let mut out = Vec::new();
        for ghost in &self.ghosts {
            let a = self.alpha_at(self.age_of(ghost, now_ms)) as f32;
            if a <= 0.0 {
                continue;
            }
            let area = ghost.area.expanded(GROW_PX * (1.0 - a));
            let corner = (0.5 * area.w.min(area.h)).min(8.0);
            let fill_a = 224.0 * a - 96.0;
            let fill_argb = if fill_a > 0.0 {
                Some(with_alpha(ghost.colour, (fill_a / 255.0).clamp(0.0, 1.0)))
            } else {
                None
            };
            let pen = (0.5 * area.w.min(area.h)).min(3.0 * a + 0.5);
            let stroke_argb = with_alpha(ghost.colour, (224.0 * a / 255.0).clamp(0.0, 1.0));
            out.push(GhostDraw { area, corner, fill_argb, stroke_argb, stroke_width: pen });
        }
        out
    }

    /// Paint the ghosts through the render seam (rounded to integer rects).
    /// Clipping and stroke width are host responsibilities; `GhostDraw` carries the full data.
    pub fn paint(&self, p: &mut impl Paint, now_ms: f64) {
        if self.ghosts.is_empty() {
            return;
        }
        for d in self.draws(now_ms) {
            if let Some(fill) = d.fill_argb {
                p.fill_rounded_rect(d.area.to_rect(), d.corner, fill);
            }
            let stroke_rect = d.area.reduced(d.stroke_width * 0.5).to_rect();
            p.stroke_rounded_rect(stroke_rect, d.corner.max(0.0), d.stroke_argb);
        }
    }

    /// The area to repaint (union of ghosts, expanded by grow + 2).
    pub fn dirty_area(&self) -> Rect {
        let mut all = RectF::default();
        for ghost in &self.ghosts {
            all = if all.is_empty() { ghost.area } else { all.union(ghost.area) };
        }
        all.expanded(GROW_PX + 2.0).to_rect()
    }

    /// Prune expired ghosts for `now_ms`. Returns the dirty area that should be repainted, or None.
    /// Matches C++: prune by real elapsed time, then clear if empty / not showing / not enabled.
    pub fn tick(&mut self, now_ms: f64, owner_showing: bool, animations_enabled: bool, reduced_effects: bool) -> Option<Rect> {
        if self.ghosts.is_empty() {
            return None;
        }
        let dirty = self.dirty_area();
        let life = self.lifetime_ms();
        self.ghosts.retain(|g| now_ms - g.start_ms < life);
        let should_clear = self.ghosts.is_empty() || !owner_showing || !Self::enabled(animations_enabled, reduced_effects);
        if should_clear {
            self.ghosts.clear();
        }
        Some(dirty)
    }

    /// Ends every fade now. Returns dirty area if there was something to clear.
    pub fn clear(&mut self) -> Option<Rect> {
        if self.ghosts.is_empty() {
            return None;
        }
        let dirty = self.dirty_area();
        self.ghosts.clear();
        Some(dirty)
    }

    /// Freeze ghosts at a fixed age (snapshots/tests), timer stopped by host.
    pub fn freeze_for_snapshot(&mut self, age_ms: f64) {
        self.frozen_age_ms = age_ms;
    }

    pub fn unfreeze(&mut self) {
        self.frozen_age_ms = -1.0;
    }
}

fn with_alpha(argb: u32, a: f32) -> u32 {
    let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    (alpha << 24) | (argb & 0x00ff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn enabled_requires_animations_and_not_reduced() {
        assert!(DeleteFade::enabled(true, false));
        assert!(!DeleteFade::enabled(false, false));
        assert!(!DeleteFade::enabled(true, true));
        assert!(!DeleteFade::enabled(false, true));
    }

    #[test]
    fn ghost_colour_keeps_hue_and_clamps_lightness() {
        // Dark red: lightness below 0.55 should be lifted.
        let c = DeleteFade::ghost_colour(0xff20_0000);
        let r = ((c >> 16) & 0xff) as f32 / 255.0;
        let g = ((c >> 8) & 0xff) as f32 / 255.0;
        let b = (c & 0xff) as f32 / 255.0;
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let l = (mx + mn) * 0.5;
        assert!(l >= 0.549 && l <= 0.801, "lightness {l}");
        // hue stays red-dominant
        assert!(r > g && r > b);
        assert_eq!(c >> 24, 0xff);
    }

    #[test]
    fn ghost_colour_clamps_bright_to_080() {
        let c = DeleteFade::ghost_colour(0xffff_ffff);
        let r = ((c >> 16) & 0xff) as f32;
        let g = ((c >> 8) & 0xff) as f32;
        let b = (c & 0xff) as f32;
        // all equal (achromatic) and near 0.80
        assert!((r - g).abs() < 1.5 && (g - b).abs() < 1.5);
        assert!(r > 190.0 && r < 215.0, "{r}");
    }

    #[test]
    fn ghost_colour_achromatic_mid_grey_stays() {
        let c = DeleteFade::ghost_colour(0xff99_9999);
        let r = ((c >> 16) & 0xff) as f32;
        let g = ((c >> 8) & 0xff) as f32;
        let b = (c & 0xff) as f32;
        assert!((r - g).abs() < 1.5 && (g - b).abs() < 1.5);
        // 0x99 is ~0.6 lightness, within range, should be preserved
        assert!((r - 153.0).abs() < 2.0, "{r}");
    }

    #[test]
    fn alpha_curve_and_lifetime() {
        let p = DeleteFade::playlist();
        approx(p.alpha_at(0.0), 1.0);
        assert!(p.alpha_at(400.0) > 0.0);
        // lifetime is where alpha drops below 0.025: ~801ms for 1000ms decay
        let life = p.lifetime_ms();
        assert!(life > 800.0 && life < 802.0, "{life}");
        assert!(p.alpha_at(life - 1.0) >= 0.0);
        assert_eq!(p.alpha_at(life + 5.0), 0.0);

        let r = DeleteFade::piano_roll();
        let life_r = r.lifetime_ms();
        assert!(life_r > 400.0 && life_r < 401.5, "{life_r}");
    }

    #[test]
    fn alpha_zero_when_decay_non_positive() {
        let f = DeleteFade::new(0.0);
        assert_eq!(f.alpha_at(0.0), 0.0);
        assert_eq!(f.lifetime_ms(), 0.0);
    }

    #[test]
    fn add_widens_tiny_rects_and_respects_guards() {
        let mut f = DeleteFade::playlist();
        // disabled by animations off
        assert!(f.add(RectF::new(10.0, 10.0, 20.0, 20.0), 0xffff0000, 0.0, false, false, true).is_none());
        assert_eq!(f.count(), 0);
        // empty
        assert!(f.add(RectF::new(10.0, 10.0, 0.0, 20.0), 0xffff0000, 0.0, true, false, true).is_none());
        // not showing and not frozen
        assert!(f.add(RectF::new(10.0, 10.0, 20.0, 20.0), 0xffff0000, 0.0, true, false, false).is_none());

        // narrow rect gets widened to at least 4px
        let dirty = f.add(RectF::new(10.0, 10.0, 2.0, 2.0), 0xff0000ff, 100.0, true, false, true);
        assert!(dirty.is_some());
        assert_eq!(f.count(), 1);
        let g = f.ghosts()[0];
        assert!(g.area.w >= 4.0 && g.area.h >= 4.0, "{:?}", g.area);
        // centre preserved
        approx((g.area.x + g.area.w * 0.5) as f64, 11.0);
        approx((g.area.y + g.area.h * 0.5) as f64, 11.0);
    }

    #[test]
    fn add_caps_at_max_ghosts() {
        let mut f = DeleteFade::playlist();
        for i in 0..MAX_GHOSTS {
            assert!(f.add(RectF::new(i as f32, 0.0, 10.0, 10.0), 0xff00ff00, 0.0, true, false, true).is_some());
        }
        assert_eq!(f.count(), MAX_GHOSTS);
        assert!(f.add(RectF::new(999.0, 0.0, 10.0, 10.0), 0xff00ff00, 0.0, true, false, true).is_none());
        assert_eq!(f.count(), MAX_GHOSTS);
    }

    #[test]
    fn dirty_area_unions_and_expands() {
        let mut f = DeleteFade::playlist();
        f.add(RectF::new(10.0, 20.0, 30.0, 40.0), 0xffff0000, 0.0, true, false, true);
        f.add(RectF::new(100.0, 20.0, 10.0, 10.0), 0xffff0000, 0.0, true, false, true);
        let d = f.dirty_area();
        // union is x=10,y=20,r=110,b=60 then expanded by 6 (grow+2)
        assert_eq!(d.x, 4);
        assert_eq!(d.y, 14);
        assert_eq!(d.right(), 116);
        assert_eq!(d.bottom(), 66);
    }

    #[test]
    fn tick_prunes_expired_and_clears_when_disabled() {
        let mut f = DeleteFade::playlist();
        f.add(RectF::new(0.0, 0.0, 10.0, 10.0), 0xffff0000, 0.0, true, false, true);
        f.add(RectF::new(20.0, 0.0, 10.0, 10.0), 0xffff0000, 500.0, true, false, true);
        // at 600ms first (age 600) still alive (< ~801), second age 100
        let dirty = f.tick(600.0, true, true, false);
        assert!(dirty.is_some());
        assert_eq!(f.count(), 2);
        // at 900ms first is expired (age 900 >= 801), second age 400 alive
        f.tick(900.0, true, true, false);
        assert_eq!(f.count(), 1);
        assert!((f.ghosts()[0].start_ms - 500.0).abs() < 0.001);

        // disabling animations clears
        f.tick(950.0, true, false, false);
        assert_eq!(f.count(), 0);
    }

    #[test]
    fn clear_returns_dirty_and_empties() {
        let mut f = DeleteFade::playlist();
        assert!(f.clear().is_none());
        f.add(RectF::new(0.0, 0.0, 10.0, 10.0), 0xffff0000, 0.0, true, false, true);
        let d = f.clear();
        assert!(d.is_some());
        assert!(!f.active());
        assert!(f.clear().is_none());
    }

    #[test]
    fn freeze_for_snapshot_drives_draws() {
        let mut f = DeleteFade::playlist();
        f.add(RectF::new(10.0, 10.0, 20.0, 20.0), 0xff336699, 0.0, true, false, true);
        f.freeze_for_snapshot(0.0);
        let draws = f.draws(99999.0); // now ignored when frozen
        assert_eq!(draws.len(), 1);
        let d = draws[0];
        // at age 0 alpha is 1: area should equal ghost area (expanded by 0)
        assert!((d.area.x - 10.0).abs() < 0.01);
        assert!((d.area.w - 20.0).abs() < 0.01);
        assert!(d.fill_argb.is_some());
        // fill alpha = 224*1 - 96 = 128
        let fill_a = (d.fill_argb.unwrap() >> 24) & 0xff;
        assert!((fill_a as i32 - 128).abs() <= 1, "{fill_a}");
        let stroke_a = (d.stroke_argb >> 24) & 0xff;
        assert!((stroke_a as i32 - 224).abs() <= 1, "{stroke_a}");

        // later age: area grows outward
        f.freeze_for_snapshot(400.0);
        let d2 = f.draws(0.0)[0];
        assert!(d2.area.w > 20.0);
        assert!(d2.area.x < 10.0);
    }

    #[test]
    fn draws_skip_expired() {
        let mut f = DeleteFade::playlist();
        f.add(RectF::new(0.0, 0.0, 10.0, 10.0), 0xffff0000, 0.0, true, false, true);
        f.freeze_for_snapshot(900.0); // past lifetime
        assert!(f.draws(0.0).is_empty());
    }
}

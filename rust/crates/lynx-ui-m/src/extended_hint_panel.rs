//! Port of `src/ui/ExtendedHintPanel.h`: the floating hint panel's geometry and hint state, without JUCE.
//!
//! The panel is click-through: only its round grip takes the mouse. The drawing is the host's.

/// The hint shown (the fields of `ui::Hint` the panel reads).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub value: String,
    pub automatable: bool,
}

/// A point (JUCE's `Point<int>` / `Point<float>`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn distance_from(self, other: Point) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }
}

pub const PANEL_WIDTH: i32 = 400;
pub const PANEL_HEIGHT: i32 = 82;
pub const GRIP_RADIUS: f32 = 34.0;

/// A rectangle in pixels (JUCE's `Rectangle<float>`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// The rectangle of `width` x `height` around `centre` (JUCE's `withCentre`).
    pub const fn from_centre(centre: Point, width: f32, height: f32) -> Self {
        Self::new(centre.x - width * 0.5, centre.y - height * 0.5, width, height)
    }
}

/// What the paint pass draws, as pure geometry: the pill, the text areas, the record dot and the grip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintGeometry {
    /// 1, or 0.22 while the grip is hovered.
    pub alpha: f32,
    /// The whole panel. Only its right end is round.
    pub pill: Rect,
    /// Half the pill's height.
    pub pill_radius: f32,
    /// The radial shade's centre: the grip.
    pub shade_centre: Point,
    /// The shade's radius: its centre is darkest, the left edge lightest.
    pub shade_radius: f32,
    /// The hint's line, inset from the left and clear of the grip.
    pub hint_text: Rect,
    /// The value's line, under the hint.
    pub value_text: Rect,
    /// The automatable control's red dot.
    pub record_dot: Rect,
    /// The grip's ring.
    pub grip_ring: Rect,
    pub grip_ring_thickness: f32,
    /// The grip's four dots, in the C++ order: top left, bottom left, top right, bottom right.
    pub grip_dots: [Rect; 4],
}

/// The panel's state: the hint shown, whether its value is live, and whether it is faded.
#[derive(Clone, Debug, Default)]
pub struct ExtendedHintPanel {
    shown: Hint,
    shown_live: bool,
    faded: bool,
    grabbed_at: Point,
    width: i32,
    height: i32,
}

impl ExtendedHintPanel {
    pub fn new() -> Self {
        Self { width: PANEL_WIDTH, height: PANEL_HEIGHT, ..Default::default() }
    }

    pub fn hint(&self) -> &Hint {
        &self.shown
    }
    pub fn shown_live(&self) -> bool {
        self.shown_live
    }
    pub fn faded(&self) -> bool {
        self.faded
    }

    /// Shows `hint`; true when it changed (the host repaints only then).
    pub fn set_hint(&mut self, hint: Hint, live: bool) -> bool {
        if hint == self.shown && live == self.shown_live {
            return false;
        }
        self.shown = hint;
        self.shown_live = live;
        true
    }

    /// The grip's centre.
    pub fn grip_centre(&self) -> Point {
        Point::new(self.width as f32 - 41.0, self.height as f32 * 0.5)
    }

    pub fn grip_contains(&self, p: Point) -> bool {
        p.distance_from(self.grip_centre()) <= GRIP_RADIUS
    }

    /// Click-through: only the grip is part of the panel for the mouse.
    pub fn hit_test(&self, x: i32, y: i32) -> bool {
        self.grip_contains(Point::new(x as f32, y as f32))
    }

    /// The geometry of the paint pass (`paint()` in the C++).
    pub fn paint_geometry(&self) -> PaintGeometry {
        let b = Rect::new(0.0, 0.0, self.width as f32, self.height as f32);
        let radius = b.height * 0.5;
        let c = self.grip_centre();
        let text = Rect::new(b.x + 5.0, b.y, b.width - 5.0 - (radius * 2.0 + 22.0), b.height);
        // the hint takes the top half (below a 2 px margin); the value the rest, 6 px above the bottom
        let hint_text = Rect::new(text.x, text.y + 2.0, text.width, b.height * 0.5 - 2.0);
        let value_text = Rect::new(text.x, text.y + b.height * 0.5, text.width, b.height * 0.5 - 6.0);
        let dot = |dx: f32, dy: f32| Rect::from_centre(Point::new(c.x + dx, c.y + dy), 5.0, 5.0);
        PaintGeometry {
            alpha: if self.faded { 0.22 } else { 1.0 },
            pill: b,
            pill_radius: radius,
            shade_centre: c,
            shade_radius: c.x, // the gradient's second point is the pill's left edge
            hint_text,
            value_text,
            record_dot: Rect::from_centre(Point::new(c.x - 52.0, c.y + 8.0), 14.0, 14.0),
            grip_ring: Rect::from_centre(c, 68.0, 68.0),
            grip_ring_thickness: 1.5,
            grip_dots: [dot(-3.5, -3.5), dot(-3.5, 3.5), dot(3.5, -3.5), dot(3.5, 3.5)],
        }
    }

    pub fn mouse_enter(&mut self) {
        self.faded = true;
    }
    pub fn mouse_exit(&mut self) {
        self.faded = false;
    }
    pub fn mouse_down(&mut self, position: Point) {
        self.grabbed_at = position;
    }

    /// A drag step: the panel's new top-left in parent coordinates, clamped to stay reachable.
    pub fn mouse_drag(&self, panel_at: Point, event: Point, parent: (i32, i32)) -> Point {
        let mut at = Point::new(
            panel_at.x + event.x - self.grabbed_at.x,
            panel_at.y + event.y - self.grabbed_at.y,
        );
        at.x = at.x.clamp(-(self.width as f32) / 2.0, parent.0 as f32 - self.width as f32 / 2.0);
        at.y = at.y.clamp(0.0, parent.1 as f32 - self.height as f32);
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_is_the_only_mouse_target() {
        let panel = ExtendedHintPanel::new();
        assert_eq!(panel.grip_centre(), Point::new(400.0 - 41.0, 41.0));
        assert!(panel.grip_contains(Point::new(359.0, 41.0)));
        assert!(!panel.grip_contains(Point::new(300.0, 41.0)));
        assert!(panel.hit_test(359, 41));
        assert!(!panel.hit_test(10, 10));
    }

    #[test]
    fn paint_geometry_follows_the_cpp() {
        let panel = ExtendedHintPanel::new();
        let g = panel.paint_geometry();
        assert_eq!(g.alpha, 1.0);
        assert_eq!(g.pill, Rect::new(0.0, 0.0, 400.0, 82.0));
        assert_eq!(g.pill_radius, 41.0);
        // radial shade: the grip is the centre, the left edge the radius
        assert_eq!(g.shade_centre, Point::new(359.0, 41.0));
        assert_eq!(g.shade_radius, 359.0);
        // text: 5 px left, radius * 2 + 22 px right; top half minus 2, bottom half minus 6
        assert_eq!(g.hint_text, Rect::new(5.0, 2.0, 291.0, 39.0));
        assert_eq!(g.value_text, Rect::new(5.0, 41.0, 291.0, 35.0));
        // record dot: 14 x 14, 52 left of the grip and 8 below its centre
        assert_eq!(g.record_dot, Rect::new(300.0, 42.0, 14.0, 14.0));
        // grip: a 68 x 68 ring, 1.5 px, and four 5 x 5 dots at +-3.5
        assert_eq!(g.grip_ring, Rect::new(325.0, 7.0, 68.0, 68.0));
        assert_eq!(g.grip_ring_thickness, 1.5);
        assert_eq!(
            g.grip_dots,
            [
                Rect::new(353.0, 35.0, 5.0, 5.0),
                Rect::new(353.0, 42.0, 5.0, 5.0),
                Rect::new(360.0, 35.0, 5.0, 5.0),
                Rect::new(360.0, 42.0, 5.0, 5.0),
            ]
        );
    }

    #[test]
    fn hover_fades_the_whole_paint() {
        let mut panel = ExtendedHintPanel::new();
        assert_eq!(panel.paint_geometry().alpha, 1.0);
        panel.mouse_enter();
        assert_eq!(panel.paint_geometry().alpha, 0.22);
        panel.mouse_exit();
        assert_eq!(panel.paint_geometry().alpha, 1.0);
    }

    #[test]
    fn set_hint_repaints_only_on_change() {
        let mut panel = ExtendedHintPanel::new();
        let hint = Hint { text: "Volume".into(), value: "50%".into(), automatable: true };
        assert!(panel.set_hint(hint.clone(), false));
        assert!(!panel.set_hint(hint.clone(), false));
        assert!(panel.set_hint(hint.clone(), true));
        assert!(panel.set_hint(Hint { value: "60%".into(), ..hint }, true));
        assert_eq!(panel.hint().value, "60%");
    }

    #[test]
    fn drag_stays_reachable() {
        let mut panel = ExtendedHintPanel::new();
        panel.mouse_down(Point::new(10.0, 10.0));
        // moved by (+20, +30)
        assert_eq!(panel.mouse_drag(Point::new(100.0, 100.0), Point::new(30.0, 40.0), (1000, 700)), Point::new(120.0, 130.0));
        // off the left: half the panel may hang out
        assert_eq!(panel.mouse_drag(Point::new(100.0, 100.0), Point::new(-500.0, 40.0), (1000, 700)).x, -200.0);
        // off the right: half the panel may hang out
        assert_eq!(panel.mouse_drag(Point::new(100.0, 100.0), Point::new(2000.0, 40.0), (1000, 700)).x, 800.0);
        // never above the parent, never past its bottom
        assert_eq!(panel.mouse_drag(Point::new(100.0, 100.0), Point::new(30.0, -500.0), (1000, 700)).y, 0.0);
        assert_eq!(panel.mouse_drag(Point::new(100.0, 100.0), Point::new(30.0, 2000.0), (1000, 700)).y, 618.0);
    }
}

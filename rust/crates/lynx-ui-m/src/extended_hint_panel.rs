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

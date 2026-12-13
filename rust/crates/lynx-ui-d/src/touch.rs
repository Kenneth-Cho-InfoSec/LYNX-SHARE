//! Touch mode's gesture state machine, with no UI toolkit in it. Port of `src/core/TouchGestures.h`.
//!
//! A finger that comes down is held back: moving past the slop gives the press and the drag to the editor,
//! lifting is a tap, staying still is a long press (the editor's right click), and a second finger pans and
//! pinches until both are up.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub long_press_ms: f64,
    pub slop: f32,
    pub two_finger: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { long_press_ms: 500.0, slop: 10.0, two_finger: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Give the held press to the editor; the drag / release follow as mouse events.
    Press,
    /// The editor's right click at `at`.
    LongPress,
    Pan,
    Pinch,
    /// The two-finger gesture ended.
    GestureEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub action: Action,
    pub at: Point,
    pub delta: Point,
    pub scale: f32,
}

impl Event {
    fn press(at: Point) -> Self {
        Self { action: Action::Press, at, delta: Point::default(), scale: 1.0 }
    }
    fn long_press(at: Point) -> Self {
        Self { action: Action::LongPress, at, delta: Point::default(), scale: 1.0 }
    }
    fn gesture_end(at: Point) -> Self {
        Self { action: Action::GestureEnd, at, delta: Point::default(), scale: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    /// One finger down, not yet known.
    Held,
    /// A one-finger edit: its events go to the editor as they come.
    Dragging,
    /// The long press was given: the finger's later events are swallowed.
    LongPress,
    /// Pan / pinch until every finger is up.
    TwoFinger,
}

#[derive(Clone, Copy, Debug, Default)]
struct Finger {
    id: i32,
    start: Point,
    at: Point,
    down: bool,
}

impl Finger {
    fn new(id: i32, p: Point) -> Self {
        Self { id, start: p, at: p, down: true }
    }
}

#[derive(Clone, Debug)]
pub struct Tracker {
    options: Options,
    now: State,
    first: Finger,
    second: Finger,
    down_ms: f64,
    out: Vec<Event>,
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl Tracker {
    pub fn new(options: Options) -> Self {
        Self { options, now: State::Idle, first: Finger::default(), second: Finger::default(), down_ms: 0.0, out: Vec::new() }
    }

    pub fn state(&self) -> State {
        self.now
    }

    pub fn set_two_finger(&mut self, on: bool) {
        self.options.two_finger = on;
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// A finger's press, by id. True = swallowed.
    pub fn down(&mut self, id: i32, p: Point, ms: f64) -> bool {
        match self.now {
            State::Idle => {
                self.first = Finger::new(id, p);
                self.down_ms = ms;
                self.now = State::Held;
                true
            }
            State::Held if self.options.two_finger && id != self.first.id => {
                self.second = Finger::new(id, p);
                self.now = State::TwoFinger;
                true
            }
            State::Held if id != self.first.id => {
                self.press();
                self.now = State::Dragging;
                true
            }
            _ => self.now != State::Dragging || id != self.first.id,
        }
    }

    /// A finger's move. True = swallowed.
    pub fn move_to(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.now {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                if ((p.x - self.first.start.x).powi(2) + (p.y - self.first.start.y).powi(2)).sqrt() > self.options.slop {
                    self.press();
                    self.now = State::Dragging;
                    self.first.at = p;
                    return false;
                }
                true
            }
            State::Dragging => id != self.first.id,
            State::TwoFinger => {
                let is_first = id == self.first.id;
                let is_second = id == self.second.id;
                if (!is_first && !is_second) || !self.first.down || !self.second.down {
                    return true;
                }
                let c0 = self.centre();
                let d0 = self.distance();
                if is_first {
                    self.first.at = p;
                } else {
                    self.second.at = p;
                }
                let c1 = self.centre();
                let d1 = self.distance();
                if c1.x != c0.x || c1.y != c0.y {
                    self.out.push(Event {
                        action: Action::Pan,
                        at: c1,
                        delta: Point { x: c1.x - c0.x, y: c1.y - c0.y },
                        scale: 1.0,
                    });
                }
                if d0 > 1.0 && d1 > 1.0 && (d1 - d0).abs() > 0.0 {
                    self.out.push(Event { action: Action::Pinch, at: c1, delta: Point::default(), scale: d1 / d0 });
                }
                true
            }
            _ => self.now == State::LongPress || id != self.first.id,
        }
    }

    /// A finger's release. True = swallowed.
    pub fn up(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.now {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                self.first.at = p;
                self.press();
                self.now = State::Idle;
                false
            }
            State::Dragging => {
                if id != self.first.id {
                    return true;
                }
                self.now = State::Idle;
                false
            }
            State::LongPress => {
                if id == self.first.id {
                    self.now = State::Idle;
                }
                true
            }
            State::TwoFinger => {
                if id == self.first.id {
                    self.first.down = false;
                } else if id == self.second.id {
                    self.second.down = false;
                } else {
                    return true;
                }
                if !self.first.down && !self.second.down {
                    self.out.push(Event::gesture_end(p));
                    self.now = State::Idle;
                }
                true
            }
            _ => true,
        }
    }

    /// Time passing: the long press.
    pub fn tick(&mut self, ms: f64) {
        if self.now == State::Held && ms - self.down_ms >= self.options.long_press_ms {
            self.out.push(Event::long_press(self.first.start));
            self.now = State::LongPress;
        }
    }

    pub fn reset(&mut self) {
        self.now = State::Idle;
    }

    pub fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.out)
    }

    pub fn waiting_for_long_press(&self) -> bool {
        self.now == State::Held
    }

    fn press(&mut self) {
        self.out.push(Event::press(self.first.start));
    }

    fn centre(&self) -> Point {
        Point { x: (self.first.at.x + self.second.at.x) * 0.5, y: (self.first.at.y + self.second.at.y) * 0.5 }
    }

    fn distance(&self) -> f32 {
        ((self.first.at.x - self.second.at.x).powi(2) + (self.first.at.y - self.second.at.y).powi(2)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn a_tap_presses_then_releases() {
        let mut t = Tracker::default();
        assert!(t.down(0, p(10.0, 10.0), 0.0));
        assert_eq!(t.state(), State::Held);
        assert!(!t.up(0, p(10.0, 10.0), 50.0));
        let events = t.take();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, Action::Press);
        assert_eq!(events[0].at, p(10.0, 10.0));
    }

    #[test]
    fn a_move_past_the_slop_drags() {
        let mut t = Tracker::default();
        t.down(0, p(0.0, 0.0), 0.0);
        assert!(t.move_to(0, p(5.0, 0.0), 10.0));
        assert!(!t.move_to(0, p(20.0, 0.0), 20.0));
        assert_eq!(t.state(), State::Dragging);
        assert_eq!(t.take()[0].action, Action::Press);
        assert!(!t.up(0, p(21.0, 0.0), 30.0));
    }

    #[test]
    fn a_long_press_swallows_the_rest() {
        let mut t = Tracker::default();
        t.down(0, p(3.0, 4.0), 0.0);
        t.tick(499.0);
        assert!(t.take().is_empty());
        t.tick(500.0);
        assert_eq!(t.take()[0].action, Action::LongPress);
        assert_eq!(t.state(), State::LongPress);
        assert!(t.move_to(0, p(40.0, 40.0), 600.0));
        assert!(t.up(0, p(40.0, 40.0), 700.0));
        assert_eq!(t.state(), State::Idle);
    }

    #[test]
    fn two_fingers_pan_and_pinch() {
        let mut t = Tracker::default();
        t.down(0, p(0.0, 0.0), 0.0);
        t.down(1, p(10.0, 0.0), 10.0);
        assert_eq!(t.state(), State::TwoFinger);
        assert!(t.move_to(1, p(20.0, 0.0), 20.0));
        let events = t.take();
        assert_eq!(events[0].action, Action::Pan);
        assert_eq!(events[1].action, Action::Pinch);
        assert!(events[1].scale > 1.0);
        t.up(0, p(0.0, 0.0), 30.0);
        t.up(1, p(20.0, 0.0), 40.0);
        assert_eq!(t.take()[0].action, Action::GestureEnd);
        assert_eq!(t.state(), State::Idle);
    }

    #[test]
    fn a_second_finger_without_two_finger_mode() {
        let mut t = Tracker::new(Options { two_finger: false, ..Options::default() });
        t.down(0, p(0.0, 0.0), 0.0);
        t.down(1, p(10.0, 0.0), 10.0);
        assert_eq!(t.state(), State::Dragging);
        assert_eq!(t.take()[0].action, Action::Press);
    }
}

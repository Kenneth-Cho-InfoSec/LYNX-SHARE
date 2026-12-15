//! Touch mode (round 190pm, research190oe P23; FL Studio Mobile and BandLab on a tablet,
//! interpreted): the gestures of the fingers on an editor, as a state machine with no JUCE in it
//! (the editors feed it their touch events, `ui/TouchInput.h` turns its actions back into their own
//! mouse calls; tests feed it directly). Port of `src/core/TouchGestures.h` (`lynx::touch`).
//!
//! A finger that comes down is held back, because what it means is not known yet:
//! - it moves past the slop: a one-finger edit (draw, move, select). The press is given to the
//!   editor where it happened and the drag goes on as a mouse drag;
//! - it lifts before that: a tap (the press and the release, a click);
//! - it stays still for the long-press time: a long press, the editor's right click (its menu) at
//!   that place; nothing else of that finger reaches the editor;
//! - a second finger comes down before the first moved (two-finger mode only, the Simple layout's
//!   timeline and editor): the two fingers pan (the move of their centre) and pinch (the change of
//!   their distance) until both are up; the first finger's press never reaches the editor.
//!
//! A mouse never goes through this (the editors only feed it touch input).

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub long_press_ms: f64, // Windows' press-and-hold time
    pub slop: f32,          // px a finger may move and still be a press
    pub two_finger: bool,   // pan / pinch with two fingers (false: a second finger is ignored)
}

impl Default for Options {
    fn default() -> Self {
        Self { long_press_ms: 500.0, slop: 10.0, two_finger: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Give the held press to the editor (at `at`, the finger's first place); the drag / release
    /// follow as mouse events.
    Press,
    /// The editor's right click at `at`.
    LongPress,
    /// Two fingers moved their centre by `delta`.
    Pan,
    /// Two fingers changed their distance by `scale` (> 1 apart), around `at`.
    Pinch,
    /// The two-finger gesture ended (the last finger is up).
    GestureEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub action: Action,
    pub at: Point,
    pub delta: Point,
    pub scale: f32,
}

impl Default for Event {
    fn default() -> Self {
        Self { action: Action::Press, at: Point::default(), delta: Point::default(), scale: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Held,      // one finger down, not yet known
    Dragging,  // a one-finger edit: its events go to the editor as they come
    LongPress, // the long press was given: the finger's later events are swallowed
    TwoFinger, // pan / pinch until every finger is up
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: i32,
    start: Point,
    at: Point,
    down: bool,
}

impl Default for Finger {
    fn default() -> Self {
        Self { id: -1, start: Point::default(), at: Point::default(), down: true }
    }
}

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
        Self {
            options,
            now: State::Idle,
            first: Finger::default(),
            second: Finger::default(),
            down_ms: 0.0,
            out: Vec::new(),
        }
    }

    pub fn state(&self) -> State {
        self.now
    }

    /// Between gestures.
    pub fn set_two_finger(&mut self, on: bool) {
        self.options.two_finger = on;
    }

    /// A finger's events, by its id (the touch source's index); true = swallowed (the editor must
    /// not act on it).
    pub fn down(&mut self, id: i32, p: Point, ms: f64) -> bool {
        if self.now == State::Idle {
            self.first = Finger { id, start: p, at: p, down: true };
            self.down_ms = ms;
            self.now = State::Held;
            return true;
        }
        if self.now == State::Held && self.options.two_finger && id != self.first.id {
            self.second = Finger { id, start: p, at: p, down: true };
            self.now = State::TwoFinger;
            return true;
        }
        if self.now == State::Held && id != self.first.id {
            // (no two-finger gestures here: the first finger is a press now)
            self.press();
            self.now = State::Dragging;
            return true; // (the second finger itself is ignored)
        }
        self.now != State::Dragging || id != self.first.id
    }

    pub fn r#move(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.now {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                if (p.x - self.first.start.x).hypot(p.y - self.first.start.y) > self.options.slop {
                    self.press();
                    self.now = State::Dragging;
                    self.first.at = p;
                    return false; // (this drag reaches the editor)
                }
                true
            }
            State::Dragging => id != self.first.id,
            State::TwoFinger => {
                // `f` is `first` or `second` by id, or none.
                let is_first = id == self.first.id;
                if !is_first && id != self.second.id {
                    return true;
                }
                if !self.first.down || !self.second.down {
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
                    self.out.push(Event {
                        action: Action::Pinch,
                        at: c1,
                        delta: Point::default(),
                        scale: d1 / d0,
                    });
                }
                true
            }
            _ => self.now == State::LongPress || id != self.first.id,
        }
    }

    pub fn up(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.now {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                self.first.at = p;
                self.press(); // a tap: the press, then this release reaches the editor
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
                    self.out.push(Event {
                        action: Action::GestureEnd,
                        at: p,
                        delta: Point::default(),
                        scale: 1.0,
                    });
                    self.now = State::Idle;
                }
                true
            }
            _ => true,
        }
    }

    /// Time passing (a timer while a finger is held): the long press.
    pub fn tick(&mut self, ms: f64) {
        if self.now == State::Held && ms - self.down_ms >= self.options.long_press_ms {
            self.out.push(Event {
                action: Action::LongPress,
                at: self.first.start,
                delta: Point::default(),
                scale: 1.0,
            });
            self.now = State::LongPress;
        }
    }

    /// A finger's touch was cancelled (the window lost it): back to idle, nothing given.
    pub fn reset(&mut self) {
        self.now = State::Idle;
    }

    /// The actions since the last call.
    pub fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.out)
    }

    pub fn waiting_for_long_press(&self) -> bool {
        self.now == State::Held
    }

    fn press(&mut self) {
        self.out.push(Event {
            action: Action::Press,
            at: self.first.start,
            delta: Point::default(),
            scale: 1.0,
        });
    }

    fn centre(&self) -> Point {
        Point {
            x: (self.first.at.x + self.second.at.x) * 0.5,
            y: (self.first.at.y + self.second.at.y) * 0.5,
        }
    }

    fn distance(&self) -> f32 {
        (self.first.at.x - self.second.at.x).hypot(self.first.at.y - self.second.at.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(t: &mut Tracker) -> Vec<Action> {
        t.take().iter().map(|e| e.action).collect()
    }

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    // tg190pm_tap_drag_long_press, tg190pm_two_fingers_pan_and_pinch (Repeats190pmTests.inc).
    #[test]
    fn tap_drag_long_press() {
        // A tap: held, then the press and the release reach the editor.
        let mut t = Tracker::default();
        assert!(t.down(0, pt(100.0, 100.0), 0.0));
        assert!(actions(&mut t).is_empty() && t.state() == State::Held);
        assert!(t.waiting_for_long_press());
        assert!(t.r#move(0, pt(104.0, 103.0), 50.0)); // within the slop: still held
        assert!(!t.up(0, pt(104.0, 103.0), 120.0));
        assert_eq!(actions(&mut t), vec![Action::Press]);
        assert_eq!(t.state(), State::Idle);

        // A drag past the slop: the press, then the drag and the release go to the editor.
        let mut t = Tracker::default();
        t.down(0, pt(100.0, 100.0), 0.0);
        assert!(!t.r#move(0, pt(100.0, 115.0), 30.0));
        assert_eq!(actions(&mut t), vec![Action::Press]);
        assert_eq!(t.state(), State::Dragging);
        assert!(!t.r#move(0, pt(100.0, 140.0), 60.0));
        t.tick(2000.0); // no long press once it moves
        assert!(actions(&mut t).is_empty());
        assert!(!t.up(0, pt(100.0, 140.0), 900.0));
        assert_eq!(t.state(), State::Idle);

        // A long press: 500 ms still: the right click at the first place; later events swallowed.
        let mut t = Tracker::default();
        t.down(0, pt(50.0, 60.0), 0.0);
        t.tick(499.0);
        assert!(actions(&mut t).is_empty());
        t.tick(500.0);
        let e = t.take();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].action, Action::LongPress);
        assert_eq!((e[0].at.x, e[0].at.y), (50.0, 60.0));
        assert!(t.r#move(0, pt(90.0, 90.0), 600.0));
        assert!(t.up(0, pt(90.0, 90.0), 700.0));
        assert!(actions(&mut t).is_empty() && t.state() == State::Idle);
    }

    #[test]
    fn two_fingers_pan_and_pinch() {
        let mut t = Tracker::default();
        t.down(0, pt(100.0, 100.0), 0.0);
        assert!(t.down(1, pt(200.0, 100.0), 40.0)); // second finger first: two-finger, no press
        assert_eq!(t.state(), State::TwoFinger);
        assert!(t.take().is_empty());
        // Both move right by 30 (one finger at a time): pan sums to 30, pinch scale cancels.
        assert!(t.r#move(0, pt(130.0, 100.0), 60.0));
        assert!(t.r#move(1, pt(230.0, 100.0), 60.0));
        let (mut dx, mut scale) = (0.0f32, 1.0f32);
        for e in t.take() {
            assert!(matches!(e.action, Action::Pan | Action::Pinch));
            if e.action == Action::Pan {
                dx += e.delta.x;
            } else {
                scale *= e.scale;
            }
        }
        assert!((dx - 30.0).abs() < 1.0e-4, "dx={dx}");
        assert!((scale - 1.0).abs() < 1.0e-4, "scale={scale}");

        // Spread to twice the distance: a pinch of 2 around the centre.
        t.r#move(1, pt(330.0, 100.0), 80.0);
        let mut scale = 1.0f32;
        for e in t.take() {
            if e.action == Action::Pinch {
                scale *= e.scale;
            }
        }
        assert!((scale - 2.0).abs() < 1.0e-4, "scale={scale}");

        // One up: nothing; the last up ends the gesture; the press never came.
        assert!(t.up(0, pt(130.0, 100.0), 100.0));
        assert!(t.r#move(1, pt(400.0, 100.0), 110.0)); // one finger left: no pan
        assert!(t.take().is_empty());
        assert!(t.up(1, pt(400.0, 100.0), 120.0));
        let end = t.take();
        assert_eq!(end.len(), 1);
        assert_eq!(end[0].action, Action::GestureEnd);
        assert_eq!(t.state(), State::Idle);

        // Without two-finger gestures a second finger makes the first a press.
        let mut one = Tracker::new(Options { long_press_ms: 500.0, slop: 10.0, two_finger: false });
        one.down(0, pt(10.0, 10.0), 0.0);
        assert!(one.down(1, pt(50.0, 10.0), 10.0));
        let e = one.take();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].action, Action::Press);
        assert_eq!(one.state(), State::Dragging);
        assert!(one.r#move(1, pt(80.0, 10.0), 20.0)); // the second finger is ignored
        assert!(!one.r#move(0, pt(30.0, 10.0), 20.0)); // the first goes on as a drag

        // A finger moved first: a one-finger edit; a second finger later is ignored.
        let mut late = Tracker::default();
        late.down(0, pt(10.0, 10.0), 0.0);
        late.r#move(0, pt(40.0, 10.0), 10.0);
        late.take();
        assert!(late.down(1, pt(90.0, 10.0), 20.0) && late.state() == State::Dragging);
        assert!(late.take().is_empty());
    }

    #[test]
    fn reset_and_unknown_fingers() {
        let mut t = Tracker::default();
        // Unknown finger while idle: swallowed, still idle (move's default arm).
        assert!(t.r#move(7, pt(0.0, 0.0), 0.0));
        assert!(t.up(7, pt(0.0, 0.0), 0.0));
        t.down(0, pt(10.0, 10.0), 0.0);
        assert!(t.r#move(9, pt(50.0, 50.0), 10.0)); // not the held finger
        assert_eq!(t.state(), State::Held);
        t.reset();
        assert_eq!(t.state(), State::Idle);
        assert!(!t.waiting_for_long_press());
        t.tick(100_000.0); // nothing held: no long press
        assert!(t.take().is_empty());
    }
}

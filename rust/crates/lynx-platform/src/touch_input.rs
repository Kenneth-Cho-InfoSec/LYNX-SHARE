//! Touch mode's gesture state machines (round 190pm): a held finger is not given to the editor until
//! it is known - a tap (press + release), a drag past the slop (press, then the drag as it comes), a
//! long press still for 500 ms (the editor's right click), or, in the Simple layout, two fingers
//! panning and pinching around their centre until both are up. Port of `ui/TouchInput.{h,cpp}` and
//! the JUCE-free tracker it drives, `core/TouchGestures.h` (`lynx::touch`); the editor mouse calls,
//! the value pop-up and the suggestion card are host glue, represented here by the `Output` actions
//! a host replays. A mouse, a pen and a touchpad never go through it.

/// A point in an editor's own coordinates (`touch::Point`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// The tracker's tuning (`touch::Options`).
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

/// What a gesture resolved to (`touch::Action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Give the held press to the editor, at the finger's first place.
    Press,
    /// The long press: the editor's right click at `at`.
    LongPress,
    /// Two fingers moved their centre by `delta`.
    Pan,
    /// Two fingers changed their distance by `scale` (> 1 apart), around `at`.
    Pinch,
    /// The two-finger gesture ended (the last finger is up).
    GestureEnd,
}

/// One resolved action (`touch::Event`).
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
}

/// The tracker's state (`touch::Tracker::State`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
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

#[derive(Clone, Copy, Debug, PartialEq)]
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

fn hypot(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// `lynx::touch::Tracker`: a finger's events, by its id; true means swallowed (the editor must not
/// act on it). A finger that comes down is held back until it moves past the slop, lifts (a tap),
/// stays still for the long-press time, or a second finger joins it.
#[derive(Clone, Debug)]
pub struct Tracker {
    options: Options,
    state: State,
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
        Self { options, state: State::Idle, first: Finger::default(), second: Finger::default(), down_ms: 0.0, out: Vec::new() }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn set_two_finger(&mut self, on: bool) {
        self.options.two_finger = on;
    }

    /// A finger came down. True = swallowed.
    pub fn down(&mut self, id: i32, p: Point, ms: f64) -> bool {
        if self.state == State::Idle {
            self.first = Finger { id, start: p, at: p, down: true };
            self.down_ms = ms;
            self.state = State::Held;
            return true;
        }
        if self.state == State::Held && self.options.two_finger && id != self.first.id {
            self.second = Finger { id, start: p, at: p, down: true };
            self.state = State::TwoFinger;
            return true;
        }
        if self.state == State::Held && id != self.first.id {
            // no two-finger gestures here: the first finger is a press now
            self.press();
            self.state = State::Dragging;
            return true; // (the second finger itself is ignored)
        }
        self.state != State::Dragging || id != self.first.id
    }

    /// A finger moved. True = swallowed.
    pub fn move_(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.state {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                if hypot(p.x - self.first.start.x, p.y - self.first.start.y) > self.options.slop {
                    self.press();
                    self.state = State::Dragging;
                    self.first.at = p;
                    return false; // (this drag reaches the editor)
                }
                true
            }
            State::Dragging => id != self.first.id,
            State::TwoFinger => {
                let which = if id == self.first.id {
                    Which::First
                } else if id == self.second.id {
                    Which::Second
                } else {
                    return true;
                };
                if !self.first.down || !self.second.down {
                    return true;
                }
                let c0 = self.centre();
                let d0 = self.distance();
                match which {
                    Which::First => self.first.at = p,
                    Which::Second => self.second.at = p,
                }
                let c1 = self.centre();
                let d1 = self.distance();
                if c1.x != c0.x || c1.y != c0.y {
                    self.out.push(Event { action: Action::Pan, at: c1, delta: Point::new(c1.x - c0.x, c1.y - c0.y), scale: 1.0 });
                }
                if d0 > 1.0 && d1 > 1.0 && (d1 - d0).abs() > 0.0 {
                    self.out.push(Event { action: Action::Pinch, at: c1, delta: Point::default(), scale: d1 / d0 });
                }
                true
            }
            _ => self.state == State::LongPress || id != self.first.id,
        }
    }

    /// A finger lifted. True = swallowed.
    pub fn up(&mut self, id: i32, p: Point, _ms: f64) -> bool {
        match self.state {
            State::Held => {
                if id != self.first.id {
                    return true;
                }
                self.first.at = p;
                self.press(); // a tap: the press, then this release reaches the editor
                self.state = State::Idle;
                false
            }
            State::Dragging => {
                if id != self.first.id {
                    return true;
                }
                self.state = State::Idle;
                false
            }
            State::LongPress => {
                if id == self.first.id {
                    self.state = State::Idle;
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
                    self.out.push(Event { action: Action::GestureEnd, at: p, delta: Point::default(), scale: 1.0 });
                    self.state = State::Idle;
                }
                true
            }
            _ => true,
        }
    }

    /// Time passing (a timer while a finger is held): the long press.
    pub fn tick(&mut self, ms: f64) {
        if self.state == State::Held && ms - self.down_ms >= self.options.long_press_ms {
            self.out.push(Event { action: Action::LongPress, at: self.first.start, delta: Point::default(), scale: 1.0 });
            self.state = State::LongPress;
        }
    }

    /// A finger's touch was cancelled (the window lost it): back to idle, nothing given.
    pub fn reset(&mut self) {
        self.state = State::Idle;
    }

    /// The actions since the last call.
    pub fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.out)
    }

    pub fn waiting_for_long_press(&self) -> bool {
        self.state == State::Held
    }

    fn press(&mut self) {
        let at = self.first.start;
        self.out.push(Event::press(at));
    }

    fn centre(&self) -> Point {
        Point::new((self.first.at.x + self.second.at.x) * 0.5, (self.first.at.y + self.second.at.y) * 0.5)
    }

    fn distance(&self) -> f32 {
        hypot(self.first.at.x - self.second.at.x, self.first.at.y - self.second.at.y)
    }
}

#[derive(Clone, Copy)]
enum Which {
    First,
    Second,
}

/// The touch-mode switches (`touchmode::enabled` / `asked` / `simpleLayout` /
/// `forceTouchForTests` / `testClockMs`), as one value a host keeps and saves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switches {
    pub enabled: bool,
    pub asked: bool,
    pub simple_layout: bool,
    pub force_touch_for_tests: bool,
    /// < 0: the real clock.
    pub test_clock_ms: f64,
}

impl Default for Switches {
    fn default() -> Self {
        Self { enabled: false, asked: false, simple_layout: false, force_touch_for_tests: false, test_clock_ms: -1.0 }
    }
}

impl Switches {
    /// A finger (a touch source, or forced for tests); a mouse, pen and touchpad are not.
    pub fn is_touch(&self, source_is_touch: bool) -> bool {
        self.force_touch_for_tests || source_is_touch
    }

    pub fn active(&self, source_is_touch: bool) -> bool {
        self.enabled && self.is_touch(source_is_touch)
    }

    /// The test clock when set (>= 0), else the host's real millisecond counter.
    pub fn now_ms(&self, real_ms: f64) -> f64 {
        if self.test_clock_ms >= 0.0 { self.test_clock_ms } else { real_ms }
    }
}

/// How many fingers the screen takes (Windows' SM_MAXIMUMTOUCHES; 0 = no touch screen, or not
/// known here - Linux / macOS suggest Touch mode when a first finger is seen instead).
pub fn touch_screen_points(windows_metric: i32) -> i32 {
    if cfg!(windows) { windows_metric } else { 0 }
}

/// One finger's event as `ui/TouchInput` sees it (the `juce::MouseEvent` fields it reads).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FingerEvent {
    pub position: Point,
    /// The touch source's index.
    pub finger: i32,
    pub source_is_touch: bool,
    pub popup_menu: bool,
    pub middle_button: bool,
}

impl FingerEvent {
    pub fn new(position: Point, finger: i32, source_is_touch: bool) -> Self {
        Self { position, finger, source_is_touch, popup_menu: false, middle_button: false }
    }
}

/// What a resolved gesture asks the host editor to do, in place of its mouse calls: replay the
/// held press, make the long press's right click at its place, pan by a delta, or pinch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Output {
    Press(Point),
    LongPress(Point),
    Pan(f32, f32),
    Pinch(f32, Point),
}

/// One editor's touch input (`touchmode::Deferral`): first in its mouseDown / mouseDrag / mouseUp,
/// `if (touch.mouse_down (e)) return;`. Its timer is the host's: poll `waiting_for_long_press`
/// and call `tick` every 50 ms while it holds.
#[derive(Clone, Debug)]
pub struct Deferral {
    pub switches: Switches,
    /// Two-finger gestures are wanted (the Simple layout also needs `simple_layout` and a pan hook).
    pub two_finger: bool,
    pub has_pan: bool,
    pub has_pinch: bool,
    /// Tests: the finger id the next events carry (>= 0; one mouse source plays two fingers),
    /// -1 = the source's index.
    pub finger_override: i32,
    /// The editor is still there to receive the replayed calls.
    pub has_owner: bool,
    tracker: Tracker,
    held: Option<FingerEvent>,
    in_replay: bool,
    outputs: Vec<Output>,
}

impl Default for Deferral {
    fn default() -> Self {
        Self {
            switches: Switches::default(),
            two_finger: true,
            has_pan: false,
            has_pinch: false,
            finger_override: -1,
            has_owner: true,
            tracker: Tracker::default(),
            held: None,
            in_replay: false,
            outputs: Vec::new(),
        }
    }
}

impl Deferral {
    pub fn replaying(&self) -> bool {
        self.in_replay
    }

    pub fn state_for_tests(&self) -> State {
        self.tracker.state()
    }

    /// True while the host's 50 ms timer should run.
    pub fn waiting_for_long_press(&self) -> bool {
        self.tracker.waiting_for_long_press()
    }

    fn finger(&self, e: &FingerEvent) -> i32 {
        if self.finger_override >= 0 { self.finger_override } else { e.finger }
    }

    fn active(&self, e: &FingerEvent) -> bool {
        self.switches.active(e.source_is_touch)
    }

    /// True = swallowed (the editor must not act).
    pub fn mouse_down(&mut self, e: FingerEvent, real_ms: f64) -> bool {
        if self.in_replay || !self.active(&e) || e.popup_menu || e.middle_button {
            return false;
        }
        if self.tracker.state() == State::Idle {
            self.tracker.set_two_finger(self.two_finger && self.switches.simple_layout && self.has_pan);
            self.held = Some(e);
        }
        let finger = self.finger(&e);
        let swallowed = self.tracker.down(finger, e.position, self.switches.now_ms(real_ms));
        let events = self.tracker.take();
        self.run(&events);
        swallowed
    }

    /// True = swallowed.
    pub fn mouse_drag(&mut self, e: FingerEvent, real_ms: f64) -> bool {
        if self.in_replay || !self.active(&e) || self.tracker.state() == State::Idle {
            return false;
        }
        let finger = self.finger(&e);
        let swallowed = self.tracker.move_(finger, e.position, self.switches.now_ms(real_ms));
        let events = self.tracker.take();
        self.run(&events);
        swallowed
    }

    /// True = swallowed.
    pub fn mouse_up(&mut self, e: FingerEvent, real_ms: f64) -> bool {
        if self.in_replay || !self.active(&e) || self.tracker.state() == State::Idle {
            return false;
        }
        let finger = self.finger(&e);
        let swallowed = self.tracker.up(finger, e.position, self.switches.now_ms(real_ms));
        let events = self.tracker.take();
        self.run(&events);
        if self.tracker.state() == State::Idle {
            self.held = None;
        }
        swallowed
    }

    /// The long-press timer's tick (`tickForTests` at the test clock too).
    pub fn tick(&mut self, real_ms: f64) {
        self.tracker.tick(self.switches.now_ms(real_ms));
        let events = self.tracker.take();
        self.run(&events);
    }

    /// The actions since the last call, for the host to replay.
    pub fn take_outputs(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.outputs)
    }

    fn run(&mut self, events: &[Event]) {
        if !self.has_owner {
            return;
        }
        for ev in events {
            match ev.action {
                Action::Press => {
                    if let Some(held) = self.held {
                        self.in_replay = true;
                        self.outputs.push(Output::Press(held.position));
                        self.in_replay = false;
                    }
                }
                Action::LongPress => {
                    if self.held.is_some() {
                        self.in_replay = true;
                        self.outputs.push(Output::LongPress(ev.at));
                        self.in_replay = false;
                    }
                }
                Action::Pan => {
                    if self.has_pan {
                        self.outputs.push(Output::Pan(ev.delta.x, ev.delta.y));
                    }
                }
                Action::Pinch => {
                    if self.has_pinch {
                        self.outputs.push(Output::Pinch(ev.scale, ev.at));
                    }
                }
                Action::GestureEnd => {}
            }
        }
    }
}

/// The value pop-up's step: +/- `step` per press (its default), clamped to 0..1 (`jlimit`).
pub fn nudge_value(value: f32, direction: f32, step: f32) -> f32 {
    (value + direction * step).clamp(0.0, 1.0)
}

/// The value pop-up's default step (`showValuePopup`'s).
pub const VALUE_POPUP_STEP: f32 = 0.01;
/// The pop-up's touch-size buttons (48 px, BandLab / FL Studio Mobile size).
pub const VALUE_POPUP_BUTTON_PX: i32 = 48;
/// The pop-up's size.
pub const VALUE_POPUP_SIZE: (i32, i32) = (220, 64);

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(t: &mut Tracker) -> Vec<Action> {
        t.take().iter().map(|e| e.action).collect()
    }

    fn pt(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn tap_drag_long_press() {
        // tg190pm_tap_drag_long_press (Repeats190pmTests.inc)
        {
            let mut t = Tracker::default();
            assert!(t.down(0, pt(100.0, 100.0), 0.0));
            assert!(actions(&mut t).is_empty() && t.state() == State::Held);
            assert!(t.move_(0, pt(104.0, 103.0), 50.0)); // within the slop: still held
            assert!(!t.up(0, pt(104.0, 103.0), 120.0));
            assert_eq!(actions(&mut t), vec![Action::Press]);
            assert_eq!(t.state(), State::Idle);
        }
        {
            let mut t = Tracker::default();
            t.down(0, pt(100.0, 100.0), 0.0);
            assert!(!t.move_(0, pt(100.0, 115.0), 30.0));
            assert_eq!(actions(&mut t), vec![Action::Press]);
            assert_eq!(t.state(), State::Dragging);
            assert!(!t.move_(0, pt(100.0, 140.0), 60.0));
            t.tick(2000.0); // no long press once it moves
            assert!(actions(&mut t).is_empty());
            assert!(!t.up(0, pt(100.0, 140.0), 900.0));
            assert_eq!(t.state(), State::Idle);
        }
        {
            let mut t = Tracker::default();
            t.down(0, pt(50.0, 60.0), 0.0);
            t.tick(499.0);
            assert!(actions(&mut t).is_empty());
            t.tick(500.0);
            let e = t.take();
            assert_eq!(e.len(), 1);
            assert_eq!(e[0].action, Action::LongPress);
            assert_eq!((e[0].at.x, e[0].at.y), (50.0, 60.0));
            assert!(t.move_(0, pt(90.0, 90.0), 600.0));
            assert!(t.up(0, pt(90.0, 90.0), 700.0));
            assert!(actions(&mut t).is_empty() && t.state() == State::Idle);
        }
    }

    #[test]
    fn two_fingers_pan_and_pinch() {
        // tg190pm_two_fingers_pan_and_pinch (Repeats190pmTests.inc)
        let mut t = Tracker::default();
        t.down(0, pt(100.0, 100.0), 0.0);
        assert!(t.down(1, pt(200.0, 100.0), 40.0)); // a second finger before the first moved: no press
        assert_eq!(t.state(), State::TwoFinger);
        assert!(t.take().is_empty());
        assert!(t.move_(0, pt(130.0, 100.0), 60.0));
        assert!(t.move_(1, pt(230.0, 100.0), 60.0));
        let (mut dx, mut scale) = (0.0f32, 1.0f32);
        for e in t.take() {
            assert!(matches!(e.action, Action::Pan | Action::Pinch));
            if e.action == Action::Pan {
                dx += e.delta.x;
            } else {
                scale *= e.scale;
            }
        }
        assert!((dx - 30.0).abs() < 1.0e-4);
        assert!((scale - 1.0).abs() < 1.0e-4); // apart by 100 before and after
        t.move_(1, pt(330.0, 100.0), 80.0);
        scale = 1.0;
        for e in t.take() {
            if e.action == Action::Pinch {
                scale *= e.scale;
            }
        }
        assert!((scale - 2.0).abs() < 1.0e-4);
        assert!(t.up(0, pt(130.0, 100.0), 100.0));
        assert!(t.move_(1, pt(400.0, 100.0), 110.0)); // (one finger left: no pan)
        assert!(t.take().is_empty());
        assert!(t.up(1, pt(400.0, 100.0), 120.0));
        let end = t.take();
        assert_eq!(end.len(), 1);
        assert_eq!(end[0].action, Action::GestureEnd);
        assert_eq!(t.state(), State::Idle);
        // without two-finger gestures a second finger makes the first a press
        let mut one = Tracker::new(Options { long_press_ms: 500.0, slop: 10.0, two_finger: false });
        one.down(0, pt(10.0, 10.0), 0.0);
        assert!(one.down(1, pt(50.0, 10.0), 10.0));
        let e = one.take();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].action, Action::Press);
        assert_eq!(one.state(), State::Dragging);
        assert!(one.move_(1, pt(80.0, 10.0), 20.0)); // the second finger is ignored
        assert!(!one.move_(0, pt(30.0, 10.0), 20.0)); // the first goes on as a drag
        // a finger moved first: a one-finger edit; a second finger later is ignored
        let mut late = Tracker::default();
        late.down(0, pt(10.0, 10.0), 0.0);
        late.move_(0, pt(40.0, 10.0), 10.0);
        late.take();
        assert!(late.down(1, pt(90.0, 10.0), 20.0) && late.state() == State::Dragging && late.take().is_empty());
    }

    fn touch_deferral() -> Deferral {
        let mut d = Deferral::default();
        d.switches.enabled = true;
        d.switches.test_clock_ms = 0.0;
        d
    }

    #[test]
    fn deferral_tap_and_drag_reach_the_editor() {
        // TouchInput.cpp: a tap gives the held press back, then the release passes; a drag past
        // the slop gives the press and the drag goes on as a mouse drag.
        let mut d = touch_deferral();
        assert!(d.mouse_down(FingerEvent::new(pt(100.0, 100.0), 0, true), 0.0));
        assert_eq!(d.state_for_tests(), State::Held);
        assert!(d.take_outputs().is_empty());
        assert!(!d.mouse_up(FingerEvent::new(pt(104.0, 103.0), 0, true), 120.0));
        assert_eq!(d.take_outputs(), vec![Output::Press(pt(100.0, 100.0))]);

        let mut d = touch_deferral();
        d.mouse_down(FingerEvent::new(pt(100.0, 100.0), 0, true), 0.0);
        assert!(!d.mouse_drag(FingerEvent::new(pt(100.0, 115.0), 0, true), 30.0));
        assert_eq!(d.take_outputs(), vec![Output::Press(pt(100.0, 100.0))]);
        assert!(!d.mouse_drag(FingerEvent::new(pt(100.0, 140.0), 0, true), 60.0));
        assert!(d.take_outputs().is_empty());
    }

    #[test]
    fn deferral_long_press_is_the_right_click() {
        let mut d = touch_deferral();
        d.mouse_down(FingerEvent::new(pt(50.0, 60.0), 0, true), 0.0);
        assert!(d.waiting_for_long_press());
        d.switches.test_clock_ms = 499.0;
        d.tick(0.0);
        assert!(d.take_outputs().is_empty());
        d.switches.test_clock_ms = 500.0;
        d.tick(0.0);
        assert_eq!(d.take_outputs(), vec![Output::LongPress(pt(50.0, 60.0))]);
        assert!(d.mouse_drag(FingerEvent::new(pt(90.0, 90.0), 0, true), 600.0));
        assert!(d.mouse_up(FingerEvent::new(pt(90.0, 90.0), 0, true), 700.0));
        assert_eq!(d.state_for_tests(), State::Idle);
    }

    #[test]
    fn deferral_ignores_mouse_popup_and_middle() {
        // active(e) needs Touch mode on and a touch source; a popup-menu or middle press passes.
        let mut d = Deferral::default(); // enabled = false
        let e = FingerEvent::new(pt(10.0, 10.0), 0, true);
        assert!(!d.mouse_down(e, 0.0));
        d.switches.enabled = true;
        assert!(!d.mouse_down(FingerEvent::new(pt(10.0, 10.0), 0, false), 0.0)); // a mouse / pen
        let mut popup = FingerEvent::new(pt(10.0, 10.0), 0, true);
        popup.popup_menu = true;
        assert!(!d.mouse_down(popup, 0.0));
        let mut middle = FingerEvent::new(pt(10.0, 10.0), 0, true);
        middle.middle_button = true;
        assert!(!d.mouse_down(middle, 0.0));
        assert_eq!(d.state_for_tests(), State::Idle);
        // idle: drags and releases are never swallowed
        assert!(!d.mouse_drag(e, 10.0));
        assert!(!d.mouse_up(e, 10.0));
        // forced touch makes a mouse source count as a finger
        d.switches.force_touch_for_tests = true;
        assert!(d.switches.is_touch(false));
        assert!(d.mouse_down(FingerEvent::new(pt(10.0, 10.0), 0, false), 0.0));
    }

    #[test]
    fn deferral_two_fingers_only_in_the_simple_layout_with_a_pan_hook() {
        let finger = |d: &mut Deferral, x: f32, id: i32, ms: f64| d.mouse_down(FingerEvent::new(pt(x, 100.0), id, true), ms);
        let mut d = touch_deferral();
        d.switches.simple_layout = true;
        d.has_pan = true;
        d.has_pinch = true;
        finger(&mut d, 100.0, 0, 0.0);
        finger(&mut d, 200.0, 1, 40.0);
        assert_eq!(d.state_for_tests(), State::TwoFinger);
        assert!(d.take_outputs().is_empty()); // the first finger's press never came
        d.mouse_drag(FingerEvent::new(pt(130.0, 100.0), 0, true), 60.0);
        assert_eq!(d.take_outputs(), vec![Output::Pan(15.0, 0.0), Output::Pinch(0.7, pt(165.0, 100.0))]);

        // outside the Simple layout the second finger makes the first a press
        let mut d = touch_deferral();
        d.has_pan = true;
        finger(&mut d, 100.0, 0, 0.0);
        finger(&mut d, 200.0, 1, 40.0);
        assert_eq!(d.state_for_tests(), State::Dragging);
        assert_eq!(d.take_outputs(), vec![Output::Press(pt(100.0, 100.0))]);
    }

    #[test]
    fn switches_and_value_popup_nudge() {
        let mut s = Switches::default();
        assert!(!s.enabled && !s.asked && !s.simple_layout && !s.force_touch_for_tests);
        assert_eq!(s.test_clock_ms, -1.0);
        assert_eq!(s.now_ms(42.0), 42.0); // < 0: the real clock
        s.test_clock_ms = 7.0;
        assert_eq!(s.now_ms(42.0), 7.0);
        s.enabled = true;
        assert!(!s.active(false) && s.active(true));
        assert_eq!(touch_screen_points(10), if cfg!(windows) { 10 } else { 0 });
        // ValuePopup::nudge: jlimit (0, 1, get() + direction * step)
        assert_eq!(nudge_value(0.5, 1.0, VALUE_POPUP_STEP), 0.51);
        assert_eq!(nudge_value(0.5, -1.0, VALUE_POPUP_STEP), 0.49);
        assert_eq!(nudge_value(0.999, 1.0, VALUE_POPUP_STEP), 1.0);
        assert_eq!(nudge_value(0.001, -1.0, VALUE_POPUP_STEP), 0.0);
        assert_eq!(VALUE_POPUP_BUTTON_PX, 48);
        assert_eq!(VALUE_POPUP_SIZE, (220, 64));
    }

    #[test]
    fn reset_and_owner_gone() {
        let mut t = Tracker::default();
        t.down(0, pt(0.0, 0.0), 0.0);
        t.reset();
        assert_eq!(t.state(), State::Idle);
        // run() with no owner: the actions are dropped, the tracker still resolves
        let mut d = touch_deferral();
        d.has_owner = false;
        d.mouse_down(FingerEvent::new(pt(10.0, 10.0), 0, true), 0.0);
        d.switches.test_clock_ms = 500.0;
        d.tick(0.0);
        assert!(d.take_outputs().is_empty());
        assert_eq!(d.state_for_tests(), State::LongPress);
    }
}

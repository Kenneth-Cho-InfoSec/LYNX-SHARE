//! Port of `src/core/GamepadMap.{h,cpp}`: the pad state in XInput's units, dead zones and curves, the default button
//! map, the MIDI controllers each control sends, and the changes between polls. The XInput poller is `gamepad_input.rs`.

/// One pad's state, in XInput's units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub connected: bool,
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    Back,
    Start,
    LeftThumb,
    RightThumb,
    Up,
    Down,
    Left,
    Right,
}

pub const BUTTON_COUNT: usize = 14;
pub const BUTTONS: [Button; BUTTON_COUNT] = [
    Button::A,
    Button::B,
    Button::X,
    Button::Y,
    Button::LeftShoulder,
    Button::RightShoulder,
    Button::Back,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    LeftTrigger,
    RightTrigger,
    LeftX,
    LeftY,
    RightX,
    RightY,
}

pub const AXIS_COUNT: usize = 6;
pub const AXES: [Axis; AXIS_COUNT] = [Axis::LeftTrigger, Axis::RightTrigger, Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY];

/// The XINPUT_GAMEPAD_* bit of a button.
pub fn mask(b: Button) -> u16 {
    match b {
        Button::Up => 0x0001,
        Button::Down => 0x0002,
        Button::Left => 0x0004,
        Button::Right => 0x0008,
        Button::Start => 0x0010,
        Button::Back => 0x0020,
        Button::LeftThumb => 0x0040,
        Button::RightThumb => 0x0080,
        Button::LeftShoulder => 0x0100,
        Button::RightShoulder => 0x0200,
        Button::A => 0x1000,
        Button::B => 0x2000,
        Button::X => 0x4000,
        Button::Y => 0x8000,
    }
}

pub fn pressed(s: &State, b: Button) -> bool {
    s.connected && (s.buttons & mask(b)) != 0
}

const LEFT_DEAD_ZONE: f64 = 7849.0;
const RIGHT_DEAD_ZONE: f64 = 8689.0;
const TRIGGER_THRESHOLD: f64 = 30.0;

fn stick(raw_x: i16, raw_y: i16, dead_zone: f64) -> (f32, f32) {
    let (ax, ay) = (raw_x as f64, raw_y as f64);
    let magnitude = (ax * ax + ay * ay).sqrt();
    if magnitude <= dead_zone {
        return (0.0, 0.0);
    }
    let scaled = ((magnitude.min(32767.0) - dead_zone) / (32767.0 - dead_zone)).min(1.0);
    (
        (ax / magnitude * scaled).clamp(-1.0, 1.0) as f32,
        (ay / magnitude * scaled).clamp(-1.0, 1.0) as f32,
    )
}

fn trigger(raw: u8) -> f32 {
    if raw as f64 <= TRIGGER_THRESHOLD {
        0.0
    } else {
        ((raw as f64 - TRIGGER_THRESHOLD) / (255.0 - TRIGGER_THRESHOLD)) as f32
    }
}

/// An axis after its dead zone: triggers 0…1, sticks −1…1 (round dead zone).
pub fn axis(s: &State, a: Axis) -> f32 {
    if !s.connected {
        return 0.0;
    }
    match a {
        Axis::LeftTrigger => trigger(s.left_trigger),
        Axis::RightTrigger => trigger(s.right_trigger),
        Axis::LeftX => stick(s.left_x, s.left_y, LEFT_DEAD_ZONE).0,
        Axis::LeftY => stick(s.left_x, s.left_y, LEFT_DEAD_ZONE).1,
        Axis::RightX => stick(s.right_x, s.right_y, RIGHT_DEAD_ZONE).0,
        Axis::RightY => stick(s.right_x, s.right_y, RIGHT_DEAD_ZONE).1,
    }
}

/// What a button does by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    None,
    PlayStop,
    Record,
    Undo,
    Metronome,
    PreviousTrack,
    NextTrack,
    BarBack,
    BarForward,
    PreviousPattern,
    NextPattern,
    Finish,
    Hints,
}

pub type Map = [Action; BUTTON_COUNT];

/// The default button map.
pub fn default_map() -> Map {
    let mut m = [Action::None; BUTTON_COUNT];
    let mut set = |b: Button, a: Action| m[BUTTONS.iter().position(|x| *x == b).unwrap()] = a;
    set(Button::A, Action::PlayStop);
    set(Button::B, Action::Record);
    set(Button::X, Action::Undo);
    set(Button::Y, Action::Metronome);
    set(Button::Up, Action::PreviousTrack);
    set(Button::Down, Action::NextTrack);
    set(Button::Left, Action::BarBack);
    set(Button::Right, Action::BarForward);
    set(Button::LeftShoulder, Action::PreviousPattern);
    set(Button::RightShoulder, Action::NextPattern);
    set(Button::Start, Action::Finish);
    set(Button::Back, Action::Hints);
    m
}

pub fn action_name(a: Action) -> &'static str {
    match a {
        Action::None => "",
        Action::PlayStop => "Play / stop",
        Action::Record => "Record",
        Action::Undo => "Undo",
        Action::Metronome => "Metronome",
        Action::PreviousTrack => "Previous track",
        Action::NextTrack => "Next track",
        Action::BarBack => "One bar back",
        Action::BarForward => "One bar forward",
        Action::PreviousPattern => "Previous pattern",
        Action::NextPattern => "Next pattern",
        Action::Finish => "Export",
        Action::Hints => "Show this map (hold)",
    }
}

pub fn button_name(b: Button) -> &'static str {
    match b {
        Button::A => "A",
        Button::B => "B",
        Button::X => "X",
        Button::Y => "Y",
        Button::LeftShoulder => "LB",
        Button::RightShoulder => "RB",
        Button::Back => "Back",
        Button::Start => "Start",
        Button::LeftThumb => "Left stick press",
        Button::RightThumb => "Right stick press",
        Button::Up => "D-pad up",
        Button::Down => "D-pad down",
        Button::Left => "D-pad left",
        Button::Right => "D-pad right",
    }
}

/// The MIDI controller a button sends on (102…115), so Link to controller can learn it.
pub fn controller_of_button(b: Button) -> i32 {
    102 + BUTTONS.iter().position(|x| *x == b).unwrap() as i32
}

/// The MIDI controller an axis sends on (LT 20, RT 21, sticks 116…119).
pub fn controller_of_axis(a: Axis) -> i32 {
    match a {
        Axis::LeftTrigger => 20,
        Axis::RightTrigger => 21,
        Axis::LeftX => 116,
        Axis::LeftY => 117,
        Axis::RightX => 118,
        Axis::RightY => 119,
    }
}

pub fn midi_value_axis(s: &State, a: Axis) -> i32 {
    let v = axis(s, a);
    match a {
        Axis::LeftTrigger | Axis::RightTrigger => ((v * 127.0).round() as i32).clamp(0, 127),
        _ => (((v + 1.0) * 63.5).round() as i32).clamp(0, 127), // −1 → 0, 0 → 64, 1 → 127
    }
}

pub fn midi_value_button(s: &State, b: Button) -> i32 {
    if pressed(s, b) { 127 } else { 0 }
}

/// The changes from one poll to the next, in a fixed buffer (no allocation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub pressed: [Button; BUTTON_COUNT],
    pub released: [Button; BUTTON_COUNT],
    pub pressed_count: usize,
    pub released_count: usize,
    pub controller: [u8; BUTTON_COUNT + AXIS_COUNT],
    pub value: [u8; BUTTON_COUNT + AXIS_COUNT],
    pub controller_count: usize,
    pub connected_changed: bool,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            pressed: [Button::A; BUTTON_COUNT],
            released: [Button::A; BUTTON_COUNT],
            pressed_count: 0,
            released_count: 0,
            controller: [0; BUTTON_COUNT + AXIS_COUNT],
            value: [0; BUTTON_COUNT + AXIS_COUNT],
            controller_count: 0,
            connected_changed: false,
        }
    }
}

/// The button and axis changes between two polls.
pub fn compare(before: &State, now: &State) -> Changes {
    let mut c = Changes { connected_changed: before.connected != now.connected, ..Changes::default() };
    for b in BUTTONS {
        let was = pressed(before, b);
        let is = pressed(now, b);
        if is && !was {
            c.pressed[c.pressed_count] = b;
            c.pressed_count += 1;
        } else if was && !is {
            c.released[c.released_count] = b;
            c.released_count += 1;
        }
        if was != is {
            c.controller[c.controller_count] = controller_of_button(b) as u8;
            c.value[c.controller_count] = midi_value_button(now, b) as u8;
            c.controller_count += 1;
        }
    }
    for a in AXES {
        let v = midi_value_axis(now, a);
        if v != midi_value_axis(before, a) {
            c.controller[c.controller_count] = controller_of_axis(a) as u8;
            c.value[c.controller_count] = v as u8;
            c.controller_count += 1;
        }
    }
    c
}

/// dB per second at full trigger travel.
pub const VOLUME_DB_PER_SECOND: f64 = 12.0;

/// Gains in dB for the trigger volume over `dt` seconds: −dB from LT, +dB from RT.
pub fn volume_step_db(s: &State, dt: f64) -> f64 {
    (axis(s, Axis::RightTrigger) - axis(s, Axis::LeftTrigger)) as f64 * VOLUME_DB_PER_SECOND * dt.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Gamepad184aTests.inc
    #[test]
    fn gamepad184a_default_map() {
        let m = default_map();
        let at = |b: Button| m[BUTTONS.iter().position(|x| *x == b).unwrap()];
        assert_eq!(at(Button::A), Action::PlayStop);
        assert_eq!(at(Button::B), Action::Record);
        assert_eq!(at(Button::X), Action::Undo);
        assert_eq!(at(Button::Y), Action::Metronome);
        assert_eq!((at(Button::Up), at(Button::Down)), (Action::PreviousTrack, Action::NextTrack));
        assert_eq!((at(Button::Left), at(Button::Right)), (Action::BarBack, Action::BarForward));
        assert_eq!((at(Button::LeftShoulder), at(Button::RightShoulder)), (Action::PreviousPattern, Action::NextPattern));
        assert_eq!((at(Button::Start), at(Button::Back)), (Action::Finish, Action::Hints));
        assert_eq!(at(Button::LeftThumb), Action::None);
        assert!(BUTTONS.iter().all(|b| !button_name(*b).is_empty()));
    }

    #[test]
    fn gamepad184a_button_bits_are_xinputs() {
        assert_eq!((mask(Button::Up), mask(Button::Right)), (0x0001, 0x0008));
        assert_eq!((mask(Button::Start), mask(Button::Back)), (0x0010, 0x0020));
        assert_eq!((mask(Button::LeftShoulder), mask(Button::RightShoulder)), (0x0100, 0x0200));
        assert_eq!((mask(Button::A), mask(Button::Y)), (0x1000, 0x8000));
        let mut all = 0u16;
        for b in BUTTONS {
            assert_eq!(all & mask(b), 0);
            all |= mask(b);
        }
        let mut s = State { buttons: 0x1000, ..State::default() };
        assert!(!pressed(&s, Button::A)); // not connected: presses nothing
        s.connected = true;
        assert!(pressed(&s, Button::A) && !pressed(&s, Button::B));
    }

    #[test]
    fn gamepad184a_dead_zones() {
        let mut s = State { connected: true, ..State::default() };
        s.left_x = 7000;
        assert_eq!(axis(&s, Axis::LeftX), 0.0);
        s.left_x = 32767;
        assert!((axis(&s, Axis::LeftX) - 1.0).abs() < 1e-6);
        s.left_x = -32768;
        assert!((axis(&s, Axis::LeftX) + 1.0).abs() < 1e-6);
        s.left_x = 20000;
        let half = axis(&s, Axis::LeftX);
        assert!(half > 0.4 && half < 0.55);
        s.left_x = 5000;
        s.left_y = 5000;
        assert_eq!((axis(&s, Axis::LeftX), axis(&s, Axis::LeftY)), (0.0, 0.0));
        s.right_x = 8000;
        assert_eq!(axis(&s, Axis::RightX), 0.0);
        s.left_trigger = 30;
        assert_eq!(axis(&s, Axis::LeftTrigger), 0.0);
        s.left_trigger = 255;
        assert_eq!(axis(&s, Axis::LeftTrigger), 1.0);
    }

    #[test]
    fn gamepad184a_controllers_are_linkable_and_unique() {
        let mut used: Vec<i32> = BUTTONS.iter().map(|b| controller_of_button(*b)).collect();
        used.extend(AXES.iter().map(|a| controller_of_axis(*a)));
        for cc in &used {
            assert!((0..128).contains(cc));
            assert!(![1, 7, 10, 11, 64, 120, 121, 123].contains(cc)); // not a defined controller
            assert_eq!(used.iter().filter(|x| *x == cc).count(), 1);
        }
        let mut s = State { connected: true, ..State::default() };
        assert_eq!(midi_value_axis(&s, Axis::LeftX), 64);
        assert_eq!(midi_value_axis(&s, Axis::LeftTrigger), 0);
        s.left_x = 32767;
        assert_eq!(midi_value_axis(&s, Axis::LeftX), 127);
        s.left_x = -32768;
        assert_eq!(midi_value_axis(&s, Axis::LeftX), 0);
    }

    #[test]
    fn gamepad184a_changes_between_polls() {
        let before = State { connected: true, ..State::default() };
        let mut now = before;
        let mut c = compare(&before, &now);
        assert_eq!((c.pressed_count, c.released_count, c.controller_count, c.connected_changed), (0, 0, 0, false));
        now.buttons = mask(Button::A) | mask(Button::Up);
        now.right_trigger = 255;
        c = compare(&before, &now);
        assert_eq!(c.pressed_count, 2);
        assert_eq!((c.pressed[0], c.pressed[1]), (Button::A, Button::Up));
        assert_eq!(c.controller_count, 3);
        assert_eq!((c.controller[0], c.value[0]), (controller_of_button(Button::A) as u8, 127));
        assert_eq!((c.controller[2], c.value[2]), (controller_of_axis(Axis::RightTrigger) as u8, 127));
        c = compare(&now, &before);
        assert_eq!((c.released_count, c.pressed_count), (2, 0));
        assert_eq!(c.value[0], 0);
        let gone = State::default();
        c = compare(&now, &gone);
        assert!(c.connected_changed && c.released_count == 2);
        let mut drift = before;
        drift.left_x = 300;
        assert_eq!(compare(&before, &drift).controller_count, 0);
    }

    #[test]
    fn gamepad184a_trigger_volume() {
        let mut s = State { connected: true, ..State::default() };
        assert_eq!(volume_step_db(&s, 1.0 / 60.0), 0.0);
        s.right_trigger = 255;
        assert!((volume_step_db(&s, 1.0) - VOLUME_DB_PER_SECOND).abs() < 1e-9);
        s.left_trigger = 255;
        assert_eq!(volume_step_db(&s, 1.0), 0.0);
        s.right_trigger = 0;
        assert!((volume_step_db(&s, 0.5) + VOLUME_DB_PER_SECOND / 2.0).abs() < 1e-9);
    }
}

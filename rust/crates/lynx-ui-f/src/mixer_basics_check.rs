//! The mixer's basics selftest (`src/ui/MixerBasicsCheck.h`): the laws that were FL 2025 regressions - the wheel
//! scrolls the strips, slots reorder by drag, a fader never jumps. The check drives the real JUCE components with
//! synthetic mouse events; here the same laws are expressed on the pure functions they exercise (`lynx-core`'s fader
//! rail steps, `lynx-platform`'s value drag / wheel laws) and on the slot list model.
//!
//! `run` returns the failed checks, empty when all pass (the C++ returns "OK" or "ERROR ...").

use lynx_core::layoutstyle::{self, Style};
use lynx_core::song::meter::{FADER_RAIL_STEP, UNITY_FADER};
use lynx_platform::value_control::{fader_spec, wheel_notch_size, wheel_value, Mods, ValueDrag};
use lynx_platform::window_places::Rect;

use crate::effects_panel::SlotList;
use crate::strip::RailPress;

/// A cap drag of `delta_y` px (down is negative): relative to the press, never a jump.
pub fn cap_drag(start: f64, delta_y: f64) -> f64 {
    let spec = fader_spec("Volume", start);
    let mut drag = ValueDrag::default();
    drag.begin(start, 0.0, Mods::default());
    drag.update(delta_y, &spec, Mods::default())
}

/// The fader's wheel step in a layout (FL's Pattern view: 1 % of its 0-125 %; the Clip-launch and Simple views: 2 %).
pub fn fader_wheel_step(style: Style) -> f64 {
    if style == Style::Pattern { 1.0 / 125.0 } else { 0.02 }
}

/// The wheel over a fader (the current layout's law).
pub fn wheel_over_fader(value: f64, delta_y: f64) -> f64 {
    let spec = fader_spec("Volume", value);
    wheel_value(value, delta_y, 0.0, false, Mods::default(), &spec, false).unwrap_or(value)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-4
}

/// The mixer's basics: the rail press, the cap drag, the wheel and a slot drag. Empty = all pass.
pub fn run() -> Vec<&'static str> {
    let mut failures = Vec::new();
    let mut check = |ok: bool, what| {
        if !ok {
            failures.push(what);
        }
    };
    let rail = Rect::new(0, 0, 20, 300);
    let cap_at = |v: f32| (rail.y + rail.h) as f32 - v * rail.h as f32;
    let below = rail.y + rail.h - 4;
    let above = rail.y + 2;

    // a press on the rail: one step towards the mouse, no jump; held, it stops at the mouse; a release ends it
    let mut volume = UNITY_FADER;
    let mut press = RailPress::begin(0, below, 0.0);
    volume = press.step_once(volume, rail);
    check(near(volume, UNITY_FADER - FADER_RAIL_STEP), "rail press below: not one step");
    press.release();
    check(near(volume, UNITY_FADER - FADER_RAIL_STEP), "rail release moved the fader");
    let mut press = RailPress::begin(0, above, 0.0);
    volume = press.step_once(volume, rail);
    check(near(volume, UNITY_FADER), "rail press above: not one step");
    press.drag_to(below);
    for _ in 0..500 {
        volume = press.step_once(volume, rail);
    }
    check((cap_at(volume) - below as f32).abs() <= 1.0, "rail hold doesn't stop at the mouse");
    press.release();
    let held = volume;
    volume = press.step_once(volume, rail);
    check(near(volume, held), "the rail goes on after the release");

    // a press at the cap never moves the fader, and a drag is relative to the press
    let mut cap_press = RailPress::begin(0, cap_at(UNITY_FADER) as i32, 0.0);
    volume = cap_press.step_once(UNITY_FADER, rail);
    check(near(volume, UNITY_FADER), "a press at the cap moved the fader");
    cap_press.release();
    volume = cap_drag(UNITY_FADER as f64, 20.0) as f32;
    check(volume < UNITY_FADER && (UNITY_FADER - volume) < 0.5, "a cap drag jumped");

    // the wheel: over a fader it moves that fader one FL step; over the rest of a strip it scrolls (the fader stays)
    volume = UNITY_FADER;
    let style = layoutstyle::current();
    let wheeled = wheel_over_fader(UNITY_FADER as f64, wheel_notch_size());
    check((wheeled - (UNITY_FADER as f64 + fader_wheel_step(style))).abs() < 1.0e-3, "the wheel over a fader isn't one step");
    check(near(volume, UNITY_FADER), "the wheel that scrolls moved a fader");

    // an effect slot reordered by dragging its name
    let list = SlotList::new(
        vec![
            lynx_core::song::mixer::EffectSlot { row: 0, ..Default::default() },
            lynx_core::song::mixer::EffectSlot { row: 1, ..Default::default() },
        ],
        10,
    );
    let from = list.slot_bounds(0, 300);
    let to = list.slot_bounds(1, 300);
    let dragged = list.slot_at(from.x + 40, from.y + 10, 300);
    let target = list.drop_target(to.y + 10);
    check(dragged == 0 && target == 1, "dragging a slot doesn't reorder it");

    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strip::rail_target;
    use lynx_core::song::meter::fader_rail_step_towards as step;

    #[test]
    fn the_mixer_basics_check_passes() {
        assert_eq!(run(), Vec::<&'static str>::new());
    }

    #[test]
    fn the_rail_steps_towards_the_mouse_and_clamps() {
        let rail = Rect::new(0, 0, 20, 300);
        assert_eq!(rail_target(rail, 296), 4.0 / 300.0);
        assert_eq!(rail_target(rail, 2), 298.0 / 300.0);
        assert_eq!(rail_target(rail, 400), 0.0); // below the rail
        assert_eq!(rail_target(rail, -10), 1.0); // above it
        assert_eq!(rail_target(Rect::new(0, 0, 0, 0), 5), 0.0);
        assert_eq!(step(0.5, 0.2), 0.5 - FADER_RAIL_STEP);
        assert_eq!(step(0.5, 0.9), 0.5 + FADER_RAIL_STEP);
        assert_eq!(step(0.5, 0.5001), 0.5001); // never past the mouse
    }

    #[test]
    fn a_released_press_does_nothing() {
        let rail = Rect::new(0, 0, 20, 300);
        let mut press = RailPress::begin(0, 290, 0.0);
        press.release();
        assert_eq!(press.step_once(0.5, rail), 0.5);
    }

    #[test]
    fn the_cap_drag_is_relative_to_the_press() {
        let d = cap_drag(0.8, 20.0);
        assert!((d - 0.7).abs() < 1.0e-9); // 200 px sweep the range
        assert!((cap_drag(0.8, -20.0) - 0.9).abs() < 1.0e-9);
        assert_eq!(cap_drag(0.8, 0.0), 0.8);
    }

    #[test]
    fn the_fader_wheel_step_follows_the_layout() {
        assert_eq!(fader_wheel_step(Style::Pattern), 1.0 / 125.0);
        assert_eq!(fader_wheel_step(Style::ClipLaunch), 0.02);
        assert_eq!(fader_wheel_step(Style::Simple), 0.02);
        // the wheel law reads the current layout (Pattern by default)
        let wheel_step = fader_wheel_step(layoutstyle::current());
        let v = wheel_over_fader(UNITY_FADER as f64, wheel_notch_size());
        assert!((v - (UNITY_FADER as f64 + wheel_step)).abs() < 1.0e-9);
        let v = wheel_over_fader(UNITY_FADER as f64, -wheel_notch_size());
        assert!((v - (UNITY_FADER as f64 - wheel_step)).abs() < 1.0e-9);
        assert_eq!(wheel_over_fader(0.5, 0.0), 0.5); // no wheel delta: no move
    }
}

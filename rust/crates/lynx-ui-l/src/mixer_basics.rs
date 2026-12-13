//! Port of the JUCE-free logic of `src/ui/MixerBasicsCheck.h`: the checks the mixer's --selftest
//! makes of a fader (a press moves one step, a held rail stops at the mouse, the wheel's step)
//! and the geometry they use. Driving the real components is host glue.

use lynx_core::layoutstyle::{self, Style};

/// The source's `near`: a tolerance of 1e-4 by default.
pub fn near(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() < tolerance
}

/// The y of a fader value on its rail (0 at the bottom, 1 at the top), rounded.
pub fn cap_at(rail_bottom: i32, rail_height: i32, value: f32) -> i32 {
    (rail_bottom as f32 - value * rail_height as f32).round() as i32
}

/// One wheel notch over a fader: FL 2026 moves 1 % of 0..125 %, the Clip-launch and Simple
/// layouts keep LYNX's 2 % of the range.
pub fn fader_step(style: Style) -> f32 {
    if style == Style::Pattern { 1.0 / 125.0 } else { 0.02 }
}

/// The fader step in the layout shown now.
pub fn current_fader_step() -> f32 {
    fader_step(layoutstyle::current())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::UNITY_FADER;

    #[test]
    fn tolerance_is_exclusive() {
        assert!(near(1.0, 1.00005, 1e-4));
        assert!(!near(1.0, 1.0002, 1e-4));
        assert!(near(0.0, 0.0, 1e-4));
    }

    #[test]
    fn cap_position_is_the_inverse_of_the_value() {
        // a 600 px rail from y=700: unity sits above the middle
        assert_eq!(cap_at(700, 600, 0.0), 700);
        assert_eq!(cap_at(700, 600, 1.0), 100);
        assert_eq!(cap_at(700, 600, UNITY_FADER), (700.0 - UNITY_FADER * 600.0).round() as i32);
        // a 20 px drag of the cap is a fraction of the rail, never a jump
        let moved = cap_at(700, 600, UNITY_FADER) - cap_at(700, 600, UNITY_FADER - 20.0 / 600.0);
        assert_eq!(moved.abs(), 20);
    }

    #[test]
    fn wheel_step_follows_the_layout() {
        assert_eq!(fader_step(Style::Pattern), 1.0 / 125.0);
        assert_eq!(fader_step(Style::ClipLaunch), 0.02);
        assert_eq!(fader_step(Style::Simple), 0.02);
        assert_eq!(current_fader_step(), fader_step(layoutstyle::current()));
    }
}

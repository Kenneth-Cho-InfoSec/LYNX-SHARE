//! Translation of `hwheel254_notches_of_the_horizontal_wheel_only` from `tests/HWheel254Tests.inc`,
//! against the public editor-gesture wheel rules in `lynx-ui-d`. The owning crate's unit tests pin
//! the notch signs and the smooth/shift/diagonal rejections at unit magnitudes; the X11 50/256
//! presses, the vertical-wheel and empty cases, the Windows piece/whole-notch path through
//! `normalise_wheel` at the C++ magnitudes and `HORIZONTAL_WHEEL_BEATS` are not pinned there.

use lynx_ui_d::editorfeel::{horizontal_wheel_notch, normalise_wheel, HORIZONTAL_WHEEL_BEATS, WINDOWS_WHEEL_NOTCH};

#[test]
fn hwheel254_notches_of_the_horizontal_wheel_only() {
    let notch = WINDOWS_WHEEL_NOTCH; // (JUCE on Windows: WM_MOUSEHWHEEL's 120, halved, over 256)
    // Windows: a tilt to the right is a negative deltaX (JUCE turns the sign, as for a trackpad):
    // the view goes later
    assert_eq!(horizontal_wheel_notch(-notch, 0.0, false, false), 1);
    assert_eq!(horizontal_wheel_notch(notch, 0.0, false, false), -1);
    // X11's buttons 6 / 7 (JUCE patch fix 49): 50 / 256 a press
    assert_eq!(horizontal_wheel_notch(-50.0 / 256.0, 0.0, false, false), 1);
    assert_eq!(horizontal_wheel_notch(50.0 / 256.0, 0.0, false, false), -1);
    // not a horizontal wheel: the vertical wheel, a trackpad's swipe (smooth), macOS's
    // Shift+wheel (deltaX with Shift), a diagonal swipe, nothing
    assert_eq!(horizontal_wheel_notch(0.0, notch, false, false), 0);
    assert_eq!(horizontal_wheel_notch(-0.05, 0.0, true, false), 0);
    assert_eq!(horizontal_wheel_notch(-notch, 0.0, false, true), 0);
    assert_eq!(horizontal_wheel_notch(-notch, notch, false, false), 0);
    assert_eq!(horizontal_wheel_notch(0.0, 0.0, false, false), 0);
    // Windows' pieces of a notch (a high-resolution wheel, a touchpad) are made smooth first and
    // keep their own path
    let piece = normalise_wheel(-notch / 4.0, 0.0, false, true);
    assert!(piece.smooth && horizontal_wheel_notch(piece.x, piece.y, piece.smooth, false) == 0);
    let whole = normalise_wheel(-notch, 0.0, false, true);
    assert!(!whole.smooth && horizontal_wheel_notch(whole.x, whole.y, whole.smooth, false) == 1);
    // FL 2026's step (measured at two zooms, 15.5 and 384 px a bar): 1.5 beats a notch
    assert_eq!(HORIZONTAL_WHEEL_BEATS, 1.5);
}

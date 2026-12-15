//! Translation of the three cases of `tests/Pin190aoTests.inc`, against the public `to_raise`
//! rule and `PluginRef::pinned`. The first two cases are also pinned by `lynx-core`'s own
//! `pin_on_top` unit tests; the `PluginRef` default/equality case is not.

use lynx_core::pin_on_top::to_raise;
use lynx_core::song::PluginRef;

#[test]
fn pin190ao_nothing_moves_without_a_pinned_window_or_when_it_is_in_front() {
    assert!(to_raise(&[]).is_empty());
    assert!(to_raise(&[false, false, false]).is_empty());
    assert!(to_raise(&[true]).is_empty());
    assert!(to_raise(&[false, false, true]).is_empty()); // the pinned window is already in front
    assert!(to_raise(&[false, true, true]).is_empty()); // two pinned ones in front, in their own order
    assert!(to_raise(&[true, true]).is_empty());
}

#[test]
fn pin190ao_a_covered_pinned_window_comes_back_in_front() {
    // back to front: the pinned plugin window, then a window that was just clicked
    assert_eq!(to_raise(&[true, false]), vec![0]);
    assert_eq!(to_raise(&[false, true, false]), vec![1]);
    // two pinned windows keep their own order: raised back to front
    assert_eq!(to_raise(&[true, false, true, false]), vec![0, 2]);
    // a pinned window already above every plain one stays where it is
    assert_eq!(to_raise(&[true, false, true]), vec![0]);

    // after those raises (each one goes to the front, in that order) nothing is left to do: no raise loop
    let after = [false, false, false, true, true];
    assert!(to_raise(&after).is_empty());
}

#[test]
fn pin190ao_the_pin_is_off_by_default_and_part_of_the_plugin() {
    let mut a = PluginRef::default();
    let mut b = PluginRef::default();
    assert!(!a.pinned);
    assert_eq!(a, b);
    b.pinned = true;
    assert_ne!(a, b);
    a.pinned = true;
    assert_eq!(a, b);
}

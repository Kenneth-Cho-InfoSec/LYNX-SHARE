//! Edge cases of `core/LiveNote.h` (the C++ has no test of its own).

use lynx_core_h::live_note::{key, on, pack, velocity};

#[test]
fn pack_keeps_key_velocity_and_on_and_unpacks_them() {
    let p = pack(0, 60, 100, true);
    assert_eq!((key(p), velocity(p), on(p)), (60, 100, true));
    assert!(p != 0);
    let off = pack(p, 60, 0, false);
    assert_eq!((key(off), velocity(off), on(off)), (60, 0, false));
}

#[test]
fn pack_clamps_out_of_range_key_and_velocity() {
    let p = pack(0, 200, 999, true);
    assert_eq!((key(p), velocity(p)), (127, 127));
    let q = pack(0, -5, -1, false);
    assert_eq!((key(q), velocity(q)), (0, 0));
}

#[test]
fn serial_changes_even_for_the_same_note_and_never_wraps_to_zero() {
    let a = pack(0, 60, 80, true);
    let b = pack(a, 60, 80, true);
    assert!(a != b);
    assert_ne!((a >> 16) & 0xffff, 0);
    // 0xffff wraps back to 1, not 0 (0 means "no note yet")
    let top = pack(0xffff_0000, 60, 80, true);
    assert_eq!((top >> 16) & 0xffff, 1);
}

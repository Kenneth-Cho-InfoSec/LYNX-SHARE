//! Round 190ao (pain point 11, LYNX's own; FL has no pin): "Pin on top" of a plugin window. LYNX's secondary
//! windows all stay above the main window (it owns them) and take each other's place in front as they are clicked; a
//! pinned one stays above the ones that are not, without becoming a window above other programs.
//!
//! Port of `core/PinOnTop.h`."""

/// `pinned` lists LYNX's secondary windows from back to front. Returns the windows to bring forward, in the order to
/// do it (back to front, so pinned windows keep their own order among themselves), so that every pinned window ends up
/// above every window that is not. Empty when no pinned window is covered.
pub fn to_raise(pinned: &[bool]) -> Vec<i32> {
    let mut front_plain = -1i32;
    for (i, &p) in pinned.iter().enumerate() {
        if !p {
            front_plain = i as i32;
        }
    }
    let mut out = Vec::new();
    for i in 0..front_plain {
        if pinned[i as usize] {
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // pin190ao_nothing_moves_without_a_pinned_window_or_when_it_is_in_front (Pin190aoTests.inc)
    #[test]
    fn nothing_moves_without_pinned_or_when_in_front() {
        assert!(to_raise(&[]).is_empty());
        assert!(to_raise(&[false, false, false]).is_empty());
        assert!(to_raise(&[true]).is_empty());
        assert!(to_raise(&[false, false, true]).is_empty()); // the pinned window is already in front
        assert!(to_raise(&[false, true, true]).is_empty()); // two pinned ones in front, in their own order
        assert!(to_raise(&[true, true]).is_empty());
    }

    // pin190ao_a_covered_pinned_window_comes_back_in_front (Pin190aoTests.inc)
    #[test]
    fn covered_pinned_window_comes_back_in_front() {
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
}

//! The last note played on the typing keyboard or a MIDI input, packed in one word for the hint bar's
//! "Note on: C4 / velocity: 100" (FL 2026's hint bar, details190if shots/fl-hint-noteon.png; round 190ih, PLAN R3
//! DC-9): serial << 16 | on << 15 | key << 8 | velocity (0 … 127); 0 = no note yet. The serial (1 … 65535) makes
//! every note a change, even the same key again.
//!
//! Port of `core/LiveNote.h` (the C++ packed it in one atomic word; the packing law itself is pure)."""

/// Pack a note event after `previous`; the serial wraps through 65535, 0 and back to 1.
const fn clamp127(v: i32) -> u32 {
    if v < 0 {
        0
    } else if v > 127 {
        127
    } else {
        v as u32
    }
}

pub const fn pack(previous: u32, key: i32, velocity127: i32, on: bool) -> u32 {
    let next = ((previous >> 16).wrapping_add(1) & 0xffff);
    let serial = if next == 0 { 1 } else { next };
    (serial << 16) | if on { 0x8000 } else { 0 } | (clamp127(key) << 8) | clamp127(velocity127)
}

pub const fn key(packed: u32) -> i32 {
    ((packed >> 8) & 0x7f) as i32
}

pub const fn velocity(packed: u32) -> i32 {
    (packed & 0x7f) as i32
}

pub const fn on(packed: u32) -> bool {
    packed & 0x8000 != 0
}

/// The 1 … 65535 serial stamped into `packed` (0 for "no note yet").
pub const fn serial(packed: u32) -> u32 {
    packed >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks_a_note_on() {
        let p = pack(0, 60, 100, true);
        assert_eq!(serial(p), 1);
        assert_eq!(key(p), 60);
        assert_eq!(velocity(p), 100);
        assert!(on(p));
        // and a note-off of the same key is a new word (the serial moved)
        let q = pack(p, 60, 0, false);
        assert_eq!(serial(q), 2);
        assert!(!on(q));
        assert_eq!(key(q), 60);
    }

    #[test]
    fn same_key_again_still_changes_the_word() {
        let a = pack(0, 64, 90, true);
        let b = pack(a, 64, 90, true);
        assert_ne!(a, b);
        assert_eq!(key(a), key(b));
    }

    #[test]
    fn key_and_velocity_are_clamped_to_0_127() {
        let p = pack(0, 200, -3, true);
        assert_eq!(key(p), 127);
        assert_eq!(velocity(p), 0);
        let p = pack(0, -1, 500, false);
        assert_eq!(key(p), 0);
        assert_eq!(velocity(p), 127);
    }

    #[test]
    fn serial_wraps_skip_zero() {
        // previous serial 65535 -> next wraps ((65535+1)&0xffff)=0, clamped to 1
        let at_max = 65535u32 << 16;
        assert_eq!(serial(pack(at_max, 60, 1, true)), 1);
        assert_eq!(serial(pack(65534u32 << 16, 60, 1, true)), 65535);
    }

    #[test]
    fn zero_is_no_note_yet() {
        assert_eq!(serial(0), 0);
        assert_eq!(key(0), 0);
        assert_eq!(velocity(0), 0);
        assert!(!on(0));
    }
}

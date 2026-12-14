//! The last note played on the typing keyboard or a MIDI input, packed in one atomic word for the hint bar's
//! "Note on: C4 / velocity: 100" (FL 2026's hint bar, details190if shots/fl-hint-noteon.png; round 190ih, PLAN R3
//! DC-9): serial << 16 | on << 15 | key << 8 | velocity (0 … 127); 0 = no note yet. The serial (1 … 65535) makes every
//! note a change, even the same key again.
//!
//! Port of `core/LiveNote.h`.

pub fn pack(previous: u32, key: i32, velocity127: i32, on: bool) -> u32 {
    let serial = (((previous >> 16) + 1) & 0xffff).max(1);
    (serial << 16)
        | if on { 0x8000 } else { 0 }
        | ((key.clamp(0, 127) as u32) << 8)
        | velocity127.clamp(0, 127) as u32
}

pub fn key(packed: u32) -> i32 {
    ((packed >> 8) & 0x7f) as i32
}

pub fn velocity(packed: u32) -> i32 {
    (packed & 0x7f) as i32
}

pub fn on(packed: u32) -> bool {
    (packed & 0x8000) != 0
}

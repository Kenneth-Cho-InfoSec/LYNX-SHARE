//! Automation write modes (Touch / Latch / Write, with FL's Read as the default).
//! Port of `src/core/AutomationModes.h`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Read = 0,
    Touch = 1,
    Latch = 2,
    Write = 3,
}

pub fn id_of(m: Mode) -> &'static str {
    match m {
        Mode::Touch => "touch",
        Mode::Latch => "latch",
        Mode::Write => "write",
        Mode::Read => "read",
    }
}

pub fn from_id(id: &str) -> Mode {
    match id {
        "touch" => Mode::Touch,
        "latch" => Mode::Latch,
        "write" => Mode::Write,
        _ => Mode::Read,
    }
}

pub fn from_int(v: i32) -> Mode {
    match v {
        1 => Mode::Touch,
        2 => Mode::Latch,
        3 => Mode::Write,
        _ => Mode::Read,
    }
}

// FL's gesture: a control is touched while held or while it moved less than this long ago
pub const GESTURE_TIMEOUT_MS: f64 = 350.0;
// Touch's glide back to the curve
pub const TOUCH_RETURN_MS: f64 = 250.0;

// Whether a touched control still writes: Read / Touch while held or moving; Latch / Write until recording stops.
pub fn still_writing(m: Mode, held: bool, ms_since_move: f64) -> bool {
    if m == Mode::Latch || m == Mode::Write {
        return true;
    }
    held || ms_since_move < GESTURE_TIMEOUT_MS
}

// Whether a gesture's end glides back to the curve (Touch) rather than jumping (Read).
pub fn glides_back(m: Mode) -> bool {
    m == Mode::Touch
}
// Whether a gesture holds its last value to the end of the pass (Latch, Write).
pub fn holds_to_end(m: Mode) -> bool {
    m == Mode::Latch || m == Mode::Write
}
// Whether a gesture's parameter is written from the start of the pass (Write).
pub fn writes_from_start(m: Mode) -> bool {
    m == Mode::Write
}

// Touch's return time in ticks at `bpm`, at least one tick.
pub fn return_ticks(bpm: f64, ppq: i64, ms: f64) -> i64 {
    let t = (ms / 60000.0 * (if bpm > 0.0 { bpm } else { 120.0 }) * ppq as f64 + 0.5) as i64;
    if t < 1 {
        1
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automodes190pa_mode_helpers() {
        assert_eq!(id_of(Mode::Read), "read");
        assert_eq!(id_of(Mode::Touch), "touch");
        assert_eq!(id_of(Mode::Latch), "latch");
        assert_eq!(id_of(Mode::Write), "write");
        for m in [Mode::Read, Mode::Touch, Mode::Latch, Mode::Write] {
            assert_eq!(from_id(id_of(m)), m);
            assert_eq!(from_int(m as i32), m);
        }
        assert_eq!(from_id("bogus"), Mode::Read);
        assert_eq!(from_int(-1), Mode::Read);
        assert_eq!(from_int(9), Mode::Read);

        assert!(still_writing(Mode::Read, true, 1000.0));
        assert!(still_writing(Mode::Read, false, 349.0));
        assert!(!still_writing(Mode::Read, false, 350.0));
        assert!(still_writing(Mode::Latch, false, 100000.0));
        assert!(still_writing(Mode::Write, false, 100000.0));
        assert!(glides_back(Mode::Touch) && !glides_back(Mode::Read));
        assert!(holds_to_end(Mode::Latch) && holds_to_end(Mode::Write) && !holds_to_end(Mode::Touch));
        assert!(writes_from_start(Mode::Write) && !writes_from_start(Mode::Latch));

        // 250 ms at 120 BPM, 96 PPQ = 48 ticks
        assert_eq!(return_ticks(120.0, 96, TOUCH_RETURN_MS), 48);
        assert_eq!(return_ticks(0.0, 96, TOUCH_RETURN_MS), 48); // (120 BPM when unset)
        assert_eq!(return_ticks(0.0001, 96, 0.0), 1);
    }
}

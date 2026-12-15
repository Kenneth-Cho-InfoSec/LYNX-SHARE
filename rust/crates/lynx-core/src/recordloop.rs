//! FL's "Loop record" switch (round 170e3) and round 190lx's separate Punch-In / Punch-Out ends.
//! Port of `core/RecordLoop.h`.

use crate::song::project::PlayMode;

// Whether a Song-mode take records linearly (the song plays on; nothing folds back into a loop).
pub fn linear(mode: PlayMode, has_loop_region: bool, loop_record: bool, punch_loop_region: bool) -> bool {
    mode == PlayMode::Song && (!has_loop_region || !loop_record || punch_loop_region)
}

// The range an audio take keeps. `punching`: punch is on and the song has a loop region (Song mode).
// In: the take starts at the region's start (else where recording starts, `here`); out: it ends at
// the region's end (else it runs on: `open`), and only then does the post-roll stop playback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PunchEnds {
    pub r#in: i64,
    pub out: i64,
    pub stops_at_out: bool,
}

pub fn punch_ends(here: i64, loop_start: i64, loop_end: i64, punching: bool, punch_in: bool, punch_out: bool, open: i64) -> PunchEnds {
    let r#in = punching && punch_in;
    let out = punching && punch_out;
    PunchEnds { r#in: if r#in { loop_start } else { here }, out: if out { loop_end } else { open }, stops_at_out: out }
}

// The notes' rule: punch in/out is for audio and does not change where notes go.
pub fn notes_linear(mode: PlayMode, has_loop_region: bool, loop_record: bool) -> bool {
    linear(mode, has_loop_region, loop_record, false)
}

// Pattern mode with Loop record off: the position runs on past the pattern's end.
pub fn pattern_linear(mode: PlayMode, loop_record: bool) -> bool {
    mode == PlayMode::Pattern && !loop_record
}

// Where such a take's pattern starts on the transport: the start of the pass the take begins in.
pub fn pattern_origin(transport_tick: f64, pattern_length: i64) -> f64 {
    let length = if pattern_length > 0 { pattern_length as f64 } else { 1.0 };
    ((if transport_tick > 0.0 { transport_tick } else { 0.0 }) / length).floor() * length
}

#[cfg(test)]
mod tests {
    use super::*;

    // details190lx_punch_in_and_out_each_on_its_own
    #[test]
    fn punch_in_and_out_each_on_its_own() {
        const HERE: i64 = 100;
        const FROM: i64 = 1000;
        const TO: i64 = 5000;
        const OPEN: i64 = 1 << 30;
        let mut e = punch_ends(HERE, FROM, TO, true, true, true, OPEN);
        assert!(e.r#in == FROM && e.out == TO && e.stops_at_out);
        e = punch_ends(HERE, FROM, TO, true, true, false, OPEN);
        assert!(e.r#in == FROM && e.out == OPEN && !e.stops_at_out);
        e = punch_ends(HERE, FROM, TO, true, false, true, OPEN);
        assert!(e.r#in == HERE && e.out == TO && e.stops_at_out);
        e = punch_ends(HERE, FROM, TO, false, true, true, OPEN);
        assert!(e.r#in == HERE && e.out == OPEN && !e.stops_at_out);
    }

    // toolbar170e5_loop_record_off_in_pattern_mode_rule
    #[test]
    fn loop_record_off_in_pattern_mode_rule() {
        assert!(pattern_linear(PlayMode::Pattern, false));
        assert!(!pattern_linear(PlayMode::Pattern, true)); // on (the default): the pattern loops
        assert!(!pattern_linear(PlayMode::Song, false)); // Song mode keeps its own rule
        // the take's pattern starts at the start of the pass it begins in
        assert_eq!(pattern_origin(0.0, 3840), 0.0);
        assert_eq!(pattern_origin(3839.0, 3840), 0.0);
        assert_eq!(pattern_origin(3840.0, 3840), 3840.0);
        assert_eq!(pattern_origin(9000.0, 3840), 7680.0);
        assert_eq!(pattern_origin(-50.0, 3840), 0.0);
        assert_eq!(pattern_origin(100.0, 0), 100.0); // (a zero length is one tick)
        // the song's rule: linear when there is no loop region, Loop record is off, or punching
        assert!(linear(PlayMode::Song, false, true, false));
        assert!(!linear(PlayMode::Song, true, true, false));
        assert!(linear(PlayMode::Song, true, false, false));
        assert!(linear(PlayMode::Song, true, true, true));
    }
}

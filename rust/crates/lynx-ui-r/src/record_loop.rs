//! FL's "Loop record" switch and a take's punch ends. Port of `src/core/RecordLoop.h`.

use lynx_core::song::project::PlayMode;

/// Whether a Song-mode take records linearly (the song plays on; nothing folds back into a loop).
pub fn linear(mode: PlayMode, has_loop_region: bool, loop_record: bool, punch_loop_region: bool) -> bool {
    mode == PlayMode::Song && (!has_loop_region || !loop_record || punch_loop_region)
}

/// The range an audio take keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PunchEnds {
    pub r#in: i64,
    pub out: i64,
    pub stops_at_out: bool,
}

/// Live's separate Punch-In / Punch-Out switches: `punching` is punch on and the song has a loop region
/// (Song mode). In: the take starts at the region's start (else where recording starts, `here`); out:
/// it ends at the region's end (else it runs on: `open`), and only then does the post-roll stop playback.
pub fn punch_ends(
    here: i64,
    loop_start: i64,
    loop_end: i64,
    punching: bool,
    punch_in: bool,
    punch_out: bool,
    open: i64,
) -> PunchEnds {
    let r#in = punching && punch_in;
    let out = punching && punch_out;
    PunchEnds {
        r#in: if r#in { loop_start } else { here },
        out: if out { loop_end } else { open },
        stops_at_out: out,
    }
}

/// The notes' rule: punch in/out is for audio and does not change where notes go.
pub fn notes_linear(mode: PlayMode, has_loop_region: bool, loop_record: bool) -> bool {
    linear(mode, has_loop_region, loop_record, false)
}

/// Pattern mode with Loop record off: the position runs on past the pattern's end, the pattern does not
/// start over, and the notes stay where they were played (the pattern grows).
pub fn pattern_linear(mode: PlayMode, loop_record: bool) -> bool {
    mode == PlayMode::Pattern && !loop_record
}

/// Where such a take's pattern starts on the transport: the start of the pass the take begins in.
pub fn pattern_origin(transport_tick: f64, pattern_length: i64) -> f64 {
    let length = if pattern_length > 0 { pattern_length as f64 } else { 1.0 };
    ((if transport_tick > 0.0 { transport_tick } else { 0.0 }) / length).floor() * length
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar170e3_loop_record_decides_whether_song_takes_fold() {
        // on (the default): a loop region loops; no region: the song plays on
        assert!(!linear(PlayMode::Song, true, true, false));
        assert!(linear(PlayMode::Song, false, true, false));
        // off: straight through the region too
        assert!(linear(PlayMode::Song, true, false, false));
        assert!(notes_linear(PlayMode::Song, true, false));
        // punch in/out plays through the region for audio, the notes' rule stays
        assert!(linear(PlayMode::Song, true, true, true));
        assert!(!notes_linear(PlayMode::Song, true, true));
        // Pattern mode loops the pattern either way
        assert!(!linear(PlayMode::Pattern, true, false, false));
        assert!(!linear(PlayMode::Pattern, false, true, false));
    }

    #[test]
    fn toolbar170e5_loop_record_off_in_pattern_mode_rule() {
        assert!(pattern_linear(PlayMode::Pattern, false));
        assert!(!pattern_linear(PlayMode::Pattern, true));
        assert!(!pattern_linear(PlayMode::Song, false));
        assert_eq!(pattern_origin(0.0, 3840), 0.0);
        assert_eq!(pattern_origin(3839.0, 3840), 0.0);
        assert_eq!(pattern_origin(3840.0, 3840), 3840.0);
        assert_eq!(pattern_origin(9000.0, 3840), 7680.0);
        assert_eq!(pattern_origin(-50.0, 3840), 0.0);
        assert_eq!(pattern_origin(100.0, 0), 100.0);
    }

    #[test]
    fn details190lx_punch_in_and_out_each_on_its_own() {
        const HERE: i64 = 100;
        const FROM: i64 = 1000;
        const TO: i64 = 5000;
        const OPEN: i64 = 1 << 30;
        let e = punch_ends(HERE, FROM, TO, true, true, true, OPEN);
        assert!(e.r#in == FROM && e.out == TO && e.stops_at_out);
        let e = punch_ends(HERE, FROM, TO, true, true, false, OPEN);
        assert!(e.r#in == FROM && e.out == OPEN && !e.stops_at_out);
        let e = punch_ends(HERE, FROM, TO, true, false, true, OPEN);
        assert!(e.r#in == HERE && e.out == TO && e.stops_at_out);
        let e = punch_ends(HERE, FROM, TO, false, true, true, OPEN);
        assert!(e.r#in == HERE && e.out == OPEN && !e.stops_at_out);
    }

    #[test]
    fn record_loop_edges() {
        const OPEN: i64 = 1 << 30;
        // punch on but neither switch: the take runs from here to open
        let e = punch_ends(100, 1000, 5000, true, false, false, OPEN);
        assert!(e.r#in == 100 && e.out == OPEN && !e.stops_at_out);
        // punch off: both switches are ignored
        let e = punch_ends(100, 1000, 5000, false, true, true, 7);
        assert!(e.r#in == 100 && e.out == 7 && !e.stops_at_out);
        // the region wins over `here` / `open`
        let e = punch_ends(4000, 1000, 5000, true, true, true, 9);
        assert!(e.r#in == 1000 && e.out == 5000 && e.stops_at_out);
        // the default punch argument is "off"
        assert_eq!(linear(PlayMode::Song, true, true, false), notes_linear(PlayMode::Song, true, true));
        // a negative transport tick starts at 0, an exact negative multiple too
        assert_eq!(pattern_origin(-3840.0, 3840), 0.0);
        assert_eq!(pattern_origin(3841.0, 3840), 3840.0);
    }
}

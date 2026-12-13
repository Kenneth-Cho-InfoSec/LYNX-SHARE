//! FL's "Countdown before recording" and its right-click "Precount duration".
//! Port of `src/core/CountIn.h`.

pub const MAX_BARS: i32 = 4;

pub fn clamp_length(bars: i32) -> i32 {
    if bars < 1 {
        1
    } else if bars > MAX_BARS {
        MAX_BARS
    } else {
        bars
    }
}

// Ctrl+P / the toolbar button: off <-> on at the kept length. `bars` = the count-in now (0 = off).
pub fn toggled(bars: i32, length: i32) -> i32 {
    if bars > 0 {
        0
    } else {
        clamp_length(length)
    }
}

// The length kept while the count-in is `bars` (a count-in that is on sets it; off keeps `length`).
pub fn length_for(bars: i32, length: i32) -> i32 {
    clamp_length(if bars > 0 { bars } else { length })
}

// What the count-in starts as before the settings are read: a new install as FL's factory form does (1 bar).
pub fn starting_bars(settings_file_exists: bool) -> i32 {
    if settings_file_exists {
        0
    } else {
        1
    }
}

pub const ON_KEY: &str = "recordCountIn";
pub const LENGTH_KEY: &str = "recordCountInBars";

// The settings file's two keys; read in any order. `bars` = the count-in (0 = off), `length` = the kept one.
pub fn read_setting(key: &str, value: i32, bars: &mut i32, length: &mut i32) -> bool {
    if key == LENGTH_KEY {
        *length = clamp_length(value);
        if *bars > 0 {
            *bars = *length;
        }
        return true;
    }
    if key == ON_KEY {
        *length = clamp_length(*length);
        *bars = if value != 0 { *length } else { 0 };
        return true;
    }
    false
}

// FL's time display during the count-in reads "REC IN n", n = the beats left, one per beat.
pub fn beats_left(ticks_left: f64, beat_unit: i32, ppqn: i32) -> i32 {
    if !(ticks_left > 0.0) || ppqn <= 0 {
        return 0;
    }
    let beat = ppqn as f64 * 4.0 / if beat_unit > 0 { beat_unit as f64 } else { 4.0 };
    let n = (ticks_left / beat - 1.0e-6) as i32 + 1; // the beat being counted: 4 at the very start, 1 on the last
    if n < 1 {
        1
    } else {
        n
    }
}

// Live's count-in in the Arrangement Position field: negative bars counting up to 1.1.1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LivePosition {
    pub bar: i32,
    pub beat: i32,
    pub sixteenth: i32,
}

pub fn live_position(ticks_left: f64, beats_per_bar: i32, beat_unit: i32, ppqn: i32) -> LivePosition {
    if !(ticks_left > 0.0) || ppqn <= 0 {
        return LivePosition { bar: 0, beat: 1, sixteenth: 1 };
    }
    let beat = ppqn as f64 * 4.0 / if beat_unit > 0 { beat_unit as f64 } else { 4.0 };
    let bar = beat * if beats_per_bar > 0 { beats_per_bar as f64 } else { 4.0 };
    let bars_left = (ticks_left / bar - 1.0e-9) as i32 + 1; // the bar being counted: -2, then -1
    let into = {
        let v = bars_left as f64 * bar - ticks_left;
        if v > 0.0 { v } else { 0.0 }
    };
    let mut p = LivePosition { bar: -bars_left, beat: 1, sixteenth: 1 };
    p.beat = (into / beat) as i32 + 1;
    p.sixteenth = ((into - (p.beat - 1) as f64 * beat) / (ppqn as f64 / 4.0)) as i32 + 1;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iss152_count_in_toggle_keeps_its_length() {
        assert_eq!(toggled(2, 2), 0);
        assert_eq!(toggled(0, 2), 2);
        assert_eq!(toggled(0, 4), 4);
        assert_eq!(toggled(1, 1), 0);
        assert_eq!(toggled(0, 0), 1);
        assert_eq!(toggled(0, 9), 4);
        assert_eq!(length_for(2, 1), 2);
        assert_eq!(length_for(0, 4), 4);
        assert_eq!(length_for(0, -3), 1);
    }

    #[test]
    fn iss152_count_in_settings_round_trip_in_any_order() {
        for length_first in [false, true] {
            for saved in [0, 1, 2, 4] {
                let saved_length = if saved > 0 { saved } else { 2 };
                let mut bars = 0;
                let mut length = 1;
                let lines = [(ON_KEY, if saved > 0 { 1 } else { 0 }), (LENGTH_KEY, saved_length)];
                for k in 0..2 {
                    let (key, value) = lines[if length_first { 1 - k } else { k }];
                    assert!(read_setting(key, value, &mut bars, &mut length));
                }
                assert_eq!(bars, saved);
                assert_eq!(length, saved_length);
            }
        }
        assert_eq!(starting_bars(false), 1);
        assert_eq!(starting_bars(true), 0);
        let mut bars = 3;
        let mut length = 3;
        assert!(!read_setting("recordPreRoll", 2, &mut bars, &mut length));
        assert_eq!((bars, length), (3, 3));
        assert_ne!(ON_KEY, LENGTH_KEY);
    }

    #[test]
    fn livefix190jd_count_in_beats_left() {
        let q = 96;
        assert_eq!(beats_left(0.0, 4, q), 0);
        assert_eq!(beats_left(-5.0, 4, q), 0);
        assert_eq!(beats_left(4.0 * q as f64, 4, q), 4); // the start of a 1-bar count-in in 4/4
        assert_eq!(beats_left(3.0 * q as f64 + 1.0, 4, q), 4);
        assert_eq!(beats_left(3.0 * q as f64, 4, q), 3);
        assert_eq!(beats_left(1.0, 4, q), 1);
        assert_eq!(beats_left(8.0 * q as f64, 4, q), 8); // 2 bars
        assert_eq!(beats_left(6.0 * q as f64 / 2.0, 8, q), 6); // 6/8: a beat is an eighth note
    }
}

//! Round 190tb: the readouts FL 2026's hint bar shows while the mouse rests on the Playlist and the
//! Piano roll (bar : step : tick, clip lengths, the ruler's clock, a key). Port of
//! `core/HoverReadout.h`.

use crate::song::meter::TICKS_PER_STEP;
use crate::song::song::Song;

pub const FL_TICKS_PER_STEP: i32 = 24; // FL's default 96 PPQ: 4 steps a beat

pub fn bst(a: i32, b: i32, c: i32) -> String {
    format!("{a}:{b:02}:{c:02}")
}

pub fn fl_ticks_in_step(into_bar: f64) -> i32 {
    (((into_bar % TICKS_PER_STEP as f64) * FL_TICKS_PER_STEP as f64 / TICKS_PER_STEP as f64) as i32)
        .clamp(0, FL_TICKS_PER_STEP - 1)
}

// A position: on the song's time line (the Playlist: bars follow the time signature markers) or in
// a pattern (bars of the song's meter, from 0).
pub fn position(song: &Song, ticks: f64, song_time: bool) -> String {
    let ticks = ticks.max(0.0);
    let (bar, into_bar) = if song_time {
        let b = song.bar_at(ticks as i64);
        (b.number, (ticks - b.tick as f64).max(0.0))
    } else {
        let per_bar = song.meter().bar().max(1) as f64;
        ((ticks / per_bar) as i32 + 1, ticks % per_bar)
    };
    bst(bar, (into_bar / TICKS_PER_STEP as f64) as i32 + 1, fl_ticks_in_step(into_bar))
}

// A length in whole bars : steps : ticks of the song's meter.
pub fn length(song: &Song, ticks: f64) -> String {
    let ticks = ticks.max(0.0);
    let per_bar = song.meter().bar().max(1) as f64;
    let into_bar = ticks % per_bar;
    bst((ticks / per_bar) as i32, (into_bar / TICKS_PER_STEP as f64) as i32, fl_ticks_in_step(into_bar))
}

// FL's ruler time: "0'22''", "12'05''" (whole seconds).
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).floor() as i32;
    format!("{}'{:02}''", whole / 60, whole % 60)
}

// "B3 / 47": the name the caller gives (Settings › Note names) and the key number.
pub fn key(name: &str, key_number: i32) -> String {
    format!("{name} / {key_number}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // details190tb_readouts
    #[test]
    fn readouts() {
        let mut song = Song::make_default();
        song.beats_per_bar = 4;
        song.beat_unit = 4;
        let bar = song.meter().bar() as f64;
        let step = TICKS_PER_STEP as f64;
        // pattern time: from bar 1
        assert_eq!(position(&song, 0.0, false), "1:01:00");
        assert_eq!(position(&song, bar + 2.0 * step + step / 2.0, false), "2:03:12");
        assert_eq!(position(&song, 33.0 * bar + 2.0 * step + 18.0 * step / 24.0, false), "34:03:18"); // (capture A1a)
        assert_eq!(position(&song, -5.0, false), "1:01:00");
        // song time without time signature markers: the same
        assert_eq!(position(&song, 13.0 * bar + 15.0 * step + 23.0 * step / 24.0, true), "14:16:23"); // (capture A1j)
        // lengths
        assert_eq!(length(&song, 4.0 * bar), "4:00:00");
        assert_eq!(length(&song, bar), "1:00:00");
        assert_eq!(length(&song, 134.0 * bar + 8.0 * step + step / 24.0), "134:08:01");
        assert_eq!(length(&song, 0.0), "0:00:00");
        // the ruler's clock and a key
        assert_eq!(clock(22.7), "0'22''");
        assert_eq!(clock(65.0), "1'05''");
        assert_eq!(clock(-1.0), "0'00''");
        assert_eq!(key("B3", 47), "B3 / 47");
    }
}

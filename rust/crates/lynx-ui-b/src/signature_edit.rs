//! Port of `src/core/SignatureEdit.h`: time signature changes for the Simple layout.
//!
//! A change sits on a bar line, at most one per tick (a new one replaces the one there), and none
//! that would repeat the signature already in force. The top bar's box edits the signature at the
//! song's start.

use lynx_core::song::meter::meter_unit;
use lynx_core::song::{Marker, Song};

pub const MIN_NUMERATOR: i32 = 1;
pub const MAX_NUMERATOR: i32 = 16;
pub const DENOMINATORS: [i32; 4] = [2, 4, 8, 16];
pub const BANDLAB_MAX_NUMERATOR: i32 = 6;
pub const BANDLAB_DENOMINATORS: [i32; 4] = [1, 2, 4, 8];

pub fn clamp_denominator(d: i32) -> i32 {
    // (1: BandLab's top bar offers n/1)
    if d <= 1 {
        1
    } else if d <= 2 {
        2
    } else if d <= 4 {
        4
    } else if d <= 8 {
        8
    } else {
        16
    }
}

/// The signature in force at `tick`, without the change(s) at exactly `tick` (what is "before" it).
pub fn before(song: &Song, tick: i64) -> (i32, i32) {
    let mut sig = (song.beats_per_bar.max(1), meter_unit(song.beat_unit));
    for m in song.markers_ref() {
        if m.is_signature() && m.tick < tick {
            sig = (m.numerator, m.denominator);
        }
    }
    sig
}

/// The signature change at exactly `tick` (the last one there), or -1.
pub fn change_at(song: &Song, tick: i64) -> i32 {
    let mut found = -1;
    for (i, m) in song.markers_ref().iter().enumerate() {
        if m.is_signature() && m.tick == tick {
            found = i as i32;
        }
    }
    found
}

/// The signature at the song's start: a change at tick 0 wins over the song's meter.
pub fn at_start(song: &Song) -> (i32, i32) {
    if let i @ 0.. = change_at(song, 0) {
        let m = &song.markers_ref()[i as usize];
        return (m.numerator, m.denominator);
    }
    (song.beats_per_bar.max(1), meter_unit(song.beat_unit))
}

/// The bar line at or before `tick` (where a change put there takes effect).
pub fn bar_line(song: &Song, tick: i64) -> i64 {
    song.bar_at(tick.max(0)).tick
}

/// Removes every signature change at `tick`. True when one went.
pub fn remove(song: &mut Song, tick: i64) -> bool {
    let list = song.markers();
    let size = list.len();
    list.retain(|m| !(m.is_signature() && m.tick == tick));
    list.len() != size
}

/// The signature from the bar at `tick` on is `numerator` / `denominator`. At the song's start it is
/// the song's own meter (a change at tick 0 is updated instead); elsewhere a change replaces the one
/// at that bar, and a change that would repeat the signature before it is not kept. Returns the
/// bar's tick.
pub fn set(song: &mut Song, tick: i64, numerator: i32, denominator: i32) -> i64 {
    let numerator = numerator.clamp(MIN_NUMERATOR, 32);
    let denominator = clamp_denominator(denominator);
    let at = bar_line(song, tick);
    if at <= 0 {
        if change_at(song, 0) >= 0 {
            let i = change_at(song, 0) as usize;
            let m = &mut song.markers()[i];
            m.numerator = numerator;
            m.denominator = denominator;
            m.name = format!("{numerator}/{denominator}");
        } else {
            song.beats_per_bar = numerator;
            song.beat_unit = denominator;
        }
        return 0;
    }
    remove(song, at);
    if before(song, at) != (numerator, denominator) {
        song.add_marker(Marker {
            tick: at,
            name: format!("{numerator}/{denominator}"),
            numerator,
            denominator,
            ..Default::default()
        });
    }
    at
}

/// "n / d" as the top bar shows it ("7 / 8").
pub fn text(sig: (i32, i32)) -> String {
    format!("{} / {}", sig.0, sig.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Sections190olTests.inc
    #[test]
    fn sections190ol_simple_time_signature_changes() {
        let bar: i64 = 4 * lynx_core::song::meter::PPQ as i64;
        // 4/4 -> 7/8 at bar 3 -> 4/4 at bar 5: the bars, their numbers and lengths follow
        let mut song = Song::default();
        song.bpm = 120.0;
        let seven = 7 * lynx_core::song::meter::PPQ as i64 / 2;
        assert_eq!(set(&mut song, 2 * bar + 100, 7, 8), 2 * bar); // (on the bar under the pointer)
        assert_eq!(set(&mut song, 2 * bar + 2 * seven, 4, 4), 2 * bar + 2 * seven);
        let bars = song.bars_between(0, 2 * bar + 2 * seven + 2 * bar);
        assert!(bars.len() == 6 && bars[2].tick == 2 * bar && bars[2].length == seven && bars[3].length == seven && bars[4].number == 5 && bars[4].length == bar);
        assert!(song.markers_ref().len() == 2 && song.markers_ref()[0].name == "7/8" && song.markers_ref()[1].numerator == 4);
        // the top bar's box: the start's signature is the song's meter; a change that repeats what is in force is not kept
        assert!(at_start(&song) == (4, 4) && set(&mut song, 0, 3, 4) == 0 && song.beats_per_bar == 3 && song.markers_ref().len() == 2);
        set(&mut song, 0, 4, 4);
        assert!(set(&mut song, 5 * bar, 4, 4) > 0 && song.markers_ref().len() == 2); // (4/4 already: nothing added)
        // a new change at a bar replaces the one there; Delete takes it away
        set(&mut song, 2 * bar, 5, 4);
        assert!(song.markers_ref().len() == 2 && song.markers_ref()[0].numerator == 5 && change_at(&song, 2 * bar) == 0);
        assert!(remove(&mut song, 2 * bar) && !remove(&mut song, 2 * bar) && song.markers_ref().len() == 1);
        // an FL project's change at tick 0 is what the start box edits
        let mut fl = Song::default();
        fl.add_marker(Marker { tick: 0, name: "6/8".into(), numerator: 6, denominator: 8, ..Default::default() });
        assert!(at_start(&fl) == (6, 8));
        set(&mut fl, 0, 12, 8);
        assert!(fl.markers_ref().len() == 1 && fl.markers_ref()[0].numerator == 12 && fl.beats_per_bar == 4);
        assert!(clamp_denominator(3) == 4 && clamp_denominator(32) == 16 && text((7, 8)) == "7 / 8");
    }

    #[test]
    fn denominator_and_text_edges() {
        // every step of the C++ ternary chain, including below 1
        for (d, want) in [(-5, 1), (0, 1), (1, 1), (2, 2), (3, 4), (4, 4), (5, 8), (8, 8), (9, 16), (16, 16), (32, 16)] {
            assert_eq!(clamp_denominator(d), want, "denominator {d}");
        }
        assert_eq!(DENOMINATORS, [2, 4, 8, 16]);
        assert_eq!(BANDLAB_DENOMINATORS, [1, 2, 4, 8]);
        assert_eq!(text((1, 1)), "1 / 1");
        assert_eq!(text((16, 16)), "16 / 16");
    }

    #[test]
    fn before_change_at_and_at_start_edges() {
        let mut song = Song::default();
        assert_eq!((song.beats_per_bar, song.beat_unit), (4, 4));
        // a change at tick 0 is not "before" tick 0, but is before anything later
        song.add_marker(Marker { tick: 0, name: "6/8".into(), numerator: 6, denominator: 8, ..Default::default() });
        song.add_marker(Marker { tick: 100, name: "3/4".into(), numerator: 3, denominator: 4, ..Default::default() });
        song.add_marker(Marker { tick: 100, name: "5/8".into(), numerator: 5, denominator: 8, ..Default::default() });
        song.add_marker(Marker { tick: 200, name: "plain".into(), ..Default::default() }); // not a signature
        assert_eq!(before(&song, 0), (4, 4));
        assert_eq!(before(&song, 1), (6, 8));
        assert_eq!(before(&song, 100), (6, 8));
        assert_eq!(before(&song, 101), (5, 8)); // the last change at a tick wins
        assert_eq!(before(&song, 200), (5, 8));
        assert_eq!(change_at(&song, 0), 0);
        assert_eq!(change_at(&song, 100), 2);
        assert_eq!(change_at(&song, 200), -1); // a plain marker is not a change
        assert_eq!(at_start(&song), (6, 8)); // the change at 0 wins over the song's meter
        // no change at 0: the song's meter, with a bad meter still read as at least 1 over unit 4
        song.markers().remove(0);
        song.beats_per_bar = 0;
        song.beat_unit = 0;
        assert_eq!(at_start(&song), (1, 4));
        assert_eq!(before(&song, 0), (1, 4));
    }

    #[test]
    fn set_and_remove_edges() {
        let bar = Song::default().bar_ticks();
        let mut song = Song::default();
        // barLine clamps a negative or mid-bar tick to its bar
        assert_eq!(bar_line(&song, -10), 0);
        assert_eq!(bar_line(&song, bar - 1), 0);
        assert_eq!(bar_line(&song, bar), bar);

        // the start writes the song's meter and clamps the numbers (numerator 1..32, denominator 2..16 here)
        assert_eq!(set(&mut song, 0, 0, 3), 0);
        assert_eq!((song.beats_per_bar, song.beat_unit), (1, 4));
        assert_eq!(set(&mut song, 0, 40, 99), 0);
        assert_eq!((song.beats_per_bar, song.beat_unit), (32, 16));
        assert!(song.markers_ref().is_empty());

        // a change at a bar, then the same change again: removed and re-added, still one
        song.beats_per_bar = 4;
        song.beat_unit = 4;
        assert_eq!(set(&mut song, 2 * bar, 7, 8), 2 * bar);
        assert_eq!(song.markers_ref().len(), 1);
        assert_eq!(set(&mut song, 2 * bar, 7, 8), 2 * bar);
        assert_eq!(song.markers_ref().len(), 1);
        // setting the signature already in force drops the change there and adds none
        assert_eq!(set(&mut song, 2 * bar, 4, 4), 2 * bar);
        assert!(song.markers_ref().is_empty());

        // remove takes every signature change at the tick, but not a plain marker there
        song.add_marker(Marker { tick: 100, name: "6/8".into(), numerator: 6, denominator: 8, ..Default::default() });
        song.add_marker(Marker { tick: 100, name: "3/4".into(), numerator: 3, denominator: 4, ..Default::default() });
        song.add_marker(Marker { tick: 100, name: "plain".into(), ..Default::default() });
        assert!(remove(&mut song, 100));
        assert_eq!(song.markers_ref().len(), 1);
        assert_eq!(song.markers_ref()[0].name, "plain");
        assert!(!remove(&mut song, 100));

        // two changes at tick 0: the start box edits the last one
        song.add_marker(Marker { tick: 0, name: "6/8".into(), numerator: 6, denominator: 8, ..Default::default() });
        song.add_marker(Marker { tick: 0, name: "3/4".into(), numerator: 3, denominator: 4, ..Default::default() });
        set(&mut song, 0, 5, 8);
        assert_eq!(song.markers_ref().len(), 3);
        assert_eq!((song.markers_ref()[0].numerator, song.markers_ref()[0].name.as_str()), (6, "6/8"));
        assert_eq!((song.markers_ref()[1].numerator, song.markers_ref()[1].name.as_str()), (5, "5/8"));
        assert_eq!(at_start(&song), (5, 8));
    }
}

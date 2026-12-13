//! The Sections lane: named song sections over the arrangement, and their time edits. Port of
//! `core/Sections.h` (the content commands live in SectionOps, which needs ArrangeOps).
//!
//! The model is `Song::sections()`: sorted by start, no overlaps, gaps allowed, each on whole bars
//! of the meter in force.

use std::sync::atomic::{AtomicBool, Ordering};

use super::marker::Marker;
use super::project::SongSection;
use super::song::Song;

// GarageBand: "When you add an arrangement marker, it is eight bars long".
pub const DEFAULT_BARS: i32 = 8;

// GarageBand's names, in its order for new sections.
pub const PRESET_NAMES: [&str; 5] = ["Intro", "Verse", "Chorus", "Bridge", "Outro"];

// The automatic colours (colour 0), by the section's place.
pub const PALETTE: [u32; 8] =
    [0xFF5B8DEF, 0xFF4FB286, 0xFFE0A33A, 0xFFD5577A, 0xFF8E6BE0, 0xFF3FB3C4, 0xFFE07A4F, 0xFF9AAF3B];

pub fn colour_of(list: &[SongSection], index: i32) -> u32 {
    if index >= 0 && (index as usize) < list.len() && list[index as usize].colour != 0 {
        return list[index as usize].colour;
    }
    PALETTE[index.max(0) as usize % PALETTE.len()]
}

// The section that holds `tick` (start <= tick < end), or -1.
pub fn index_at(list: &[SongSection], tick: i64) -> i32 {
    for (i, s) in list.iter().enumerate() {
        if tick >= s.start && tick < s.end() {
            return i as i32;
        }
    }
    -1
}

pub fn index_of_uid(list: &[SongSection], uid: u64) -> i32 {
    list.iter().position(|s| s.uid == uid).map(|i| i as i32).unwrap_or(-1)
}

pub fn new_uid(list: &[SongSection]) -> u64 {
    list.iter().map(|s| s.uid).max().unwrap_or(0) + 1
}

// Sorted, no empty section, no overlap, a uid on each.
pub fn normalize(list: &mut Vec<SongSection>) {
    list.retain(|s| s.length > 0 && s.start >= 0);
    list.sort_by_key(|s| s.start);
    for i in 0..list.len().saturating_sub(1) {
        if list[i].end() > list[i + 1].start {
            list[i].length = list[i + 1].start - list[i].start;
        }
    }
    list.retain(|s| s.length > 0);
    for i in 0..list.len() {
        let uid = list[i].uid;
        if uid == 0 || list.iter().filter(|o| o.uid == uid).count() > 1 {
            list[i].uid = new_uid(list);
        }
    }
}

// The name a new section gets: the first preset no section has yet, else "Section N".
pub fn next_name(list: &[SongSection]) -> String {
    for name in PRESET_NAMES {
        if !list.iter().any(|s| s.name == name) {
            return name.to_string();
        }
    }
    let mut n = list.len() as i32 + 1;
    loop {
        let name = format!("Section {n}");
        if !list.iter().any(|s| s.name == name) {
            return name;
        }
        n += 1;
    }
}

// The tick `bars` whole bars after `from` (time signature changes included).
pub fn bars_after(song: &Song, from: i64, bars: i32) -> i64 {
    let mut at = from.max(0);
    for _ in 0..bars {
        at += song.bar_at(at).length.max(1);
    }
    at
}

// The bar line nearest to `tick`.
pub fn nearest_bar(song: &Song, tick: i64) -> i64 {
    let bar = song.bar_at(tick.max(0));
    if tick - bar.tick < bar.length / 2 { bar.tick } else { bar.tick + bar.length }
}

// GarageBand's "+": a section of eight bars at the end of the last one (or at the song's start).
pub fn add(song: &mut Song, name: &str) -> i32 {
    let start = song.sections_ref().last().map(|s| s.end()).unwrap_or(0);
    let length = bars_after(song, start, DEFAULT_BARS) - start;
    let list = song.sections();
    let s = SongSection {
        start,
        length,
        name: if name.is_empty() { next_name(list) } else { name.to_string() },
        colour: 0,
        uid: new_uid(list),
    };
    let uid = s.uid;
    list.push(s);
    normalize(list);
    index_of_uid(list, uid)
}

// A section over [from, to) (snapped to bars); the place must be free. Its index, or -1.
pub fn add_range(song: &mut Song, from: i64, to: i64, name: &str) -> i32 {
    let from = nearest_bar(song, from);
    let to = nearest_bar(song, to);
    let list = song.sections();
    if to <= from || list.iter().any(|s| s.start < to && s.end() > from) {
        return -1;
    }
    let s = SongSection {
        start: from,
        length: to - from,
        name: if name.is_empty() { next_name(list) } else { name.to_string() },
        colour: 0,
        uid: new_uid(list),
    };
    let uid = s.uid;
    list.push(s);
    normalize(list);
    index_of_uid(list, uid)
}

// `length` ticks open at `at`: sections from there on move right; one that holds `at` inside grows.
pub fn insert_time(list: &mut [SongSection], at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    for s in list.iter_mut() {
        if s.start >= at {
            s.start += length;
        } else if s.end() > at {
            s.length += length;
        }
    }
}

// [from, to) leaves the arrangement: what of a section lies inside goes, later ones move left.
pub fn delete_time(list: &mut Vec<SongSection>, from: i64, to: i64) {
    if to <= from {
        return;
    }
    let cut = to - from;
    for s in list.iter_mut() {
        let (start, end) = (s.start, s.end());
        let keep_start = if start < from { start } else if start < to { from } else { start - cut };
        let keep_end = if end <= from { end } else if end <= to { from } else { end - cut };
        s.start = keep_start;
        s.length = keep_end - keep_start;
    }
    list.retain(|s| s.length > 0);
}

pub fn is_plain_marker(m: &Marker) -> bool {
    !m.is_signature() && m.action == Marker::NONE
}

// The arrangement's markers with a plain marker added at each section's start (unless one of
// the same name is already there), sorted by tick. Returns them and how many were added.
pub fn markers_with_sections(markers: &[Marker], list: &[SongSection]) -> (Vec<Marker>, i32) {
    let mut out = markers.to_vec();
    let mut count = 0;
    for s in list {
        if !markers.iter().any(|m| is_plain_marker(m) && m.tick == s.start && m.name == s.name) {
            out.push(Marker { tick: s.start, name: s.name.clone(), numerator: 0, denominator: 4, ..Default::default() });
            count += 1;
        }
    }
    out.sort_by_key(|m| m.tick);
    (out, count)
}

// The lane's visibility in the Pattern layout (a LYNX extra, off by default).
static PATTERN_LANE_ON: AtomicBool = AtomicBool::new(false);
pub fn pattern_lane_on() -> bool {
    PATTERN_LANE_ON.load(Ordering::Relaxed)
}
pub fn set_pattern_lane_on(on: bool) {
    PATTERN_LANE_ON.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> i64 {
        4 * super::super::meter::PPQ as i64
    }

    fn names(song: &Song) -> String {
        song.sections_ref().iter().map(|s| s.name.as_str()).collect()
    }

    fn contiguous(song: &Song) -> bool {
        let mut next = 0;
        for s in song.sections_ref() {
            if s.start != next {
                return false;
            }
            next = s.end();
        }
        true
    }

    #[test]
    fn sections190ol_model_add_names_and_time() {
        let bar = bar();
        let mut song = Song::default();
        song.bpm = 120.0;
        for i in 0..6 {
            assert_eq!(add(&mut song, ""), i);
        }
        assert_eq!(names(&song), "IntroVerseChorusBridgeOutroSection 6");
        assert_eq!(song.sections_ref()[1].start, 8 * bar);
        assert_eq!(song.sections_ref()[5].end(), 48 * bar);
        assert!(contiguous(&song));
        assert_eq!(index_at(song.sections_ref(), 8 * bar), 1);
        assert_eq!(index_at(song.sections_ref(), 8 * bar - 1), 0);
        assert_eq!(index_at(song.sections_ref(), 48 * bar), -1);
        assert_eq!(colour_of(song.sections_ref(), 0), PALETTE[0]);
        assert_eq!(colour_of(song.sections_ref(), 9), PALETTE[1]);
        song.sections()[2].colour = 0xFF112233;
        assert_eq!(colour_of(song.sections_ref(), 2), 0xFF112233);

        let mut free = Song::default();
        free.bpm = 120.0;
        assert_eq!(add_range(&mut free, bar + 10, 3 * bar - 10, "X"), 0);
        assert_eq!(free.sections_ref()[0].start, bar);
        assert_eq!(free.sections_ref()[0].length, 2 * bar);
        assert_eq!(add_range(&mut free, 2 * bar, 4 * bar, ""), -1);

        let mut list = song.sections_ref().to_vec();
        insert_time(&mut list, 4 * bar, bar);
        assert_eq!(list[0].length, 9 * bar);
        assert_eq!(list[1].start, 9 * bar);
        assert_eq!(list[5].end(), 49 * bar);
        delete_time(&mut list, 0, 9 * bar);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].name, "Verse");
        assert_eq!(list[0].start, 0);
        delete_time(&mut list, 4 * bar, 12 * bar);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].length, 4 * bar);
        assert_eq!(list[1].start, 4 * bar);
        assert_eq!(list[1].length, 4 * bar);
        assert_eq!(list[2].start, 8 * bar);

        let mut messy = vec![
            SongSection { start: 8 * bar, length: 4 * bar, name: "b".into(), colour: 0, uid: 7 },
            SongSection { start: 0, length: 10 * bar, name: "a".into(), colour: 0, uid: 7 },
            SongSection { start: 20 * bar, length: 0, name: "empty".into(), colour: 0, uid: 0 },
        ];
        normalize(&mut messy);
        assert_eq!(messy.len(), 2);
        assert_eq!(messy[0].name, "a");
        assert_eq!(messy[0].length, 8 * bar);
        assert_ne!(messy[0].uid, messy[1].uid);
    }

    #[test]
    fn sections_export_as_plain_markers() {
        let list = vec![SongSection { start: 100, length: 50, name: "A".into(), ..Default::default() }];
        let markers = vec![
            Marker { tick: 0, name: "start".into(), ..Default::default() },
            Marker { tick: 100, name: "A".into(), ..Default::default() },
        ];
        let (out, added) = markers_with_sections(&markers, &list);
        assert_eq!(added, 0);
        assert_eq!(out.len(), 2);
        let (out, added) = markers_with_sections(&markers[..1], &list);
        assert_eq!(added, 1);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].tick, 100);
        assert!(is_plain_marker(&out[1]));
        assert!(!pattern_lane_on());
        set_pattern_lane_on(true);
        assert!(pattern_lane_on());
        set_pattern_lane_on(false);
    }
}

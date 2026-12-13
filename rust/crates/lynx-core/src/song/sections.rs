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

// --- Section commands (port of core/SectionOps.h) -----------------------------------------------------------
// Move/copy/duplicate/clear/remove/resize/replace/swap a section with everything under it, and
// sections <-> markers / scenes. Each is a plain Song edit (the engine wraps in one undo step).

use super::arrangeops;
use super::clip::{Clip, ClipKind};
use super::cliplauncher;
use super::markerplan;
use super::meter::meter_unit;
use super::sessionops;
use super::trackclips;

mod detail {
    use super::*;

    // A pinned signature change: its name starts with this byte (then its own name, "" for one the command added).
    pub const PIN_MARK: char = '\u{0001}';
    pub fn is_pin(m: &Marker) -> bool { m.is_signature() && !m.name.is_empty() && m.name.starts_with(PIN_MARK) }

    pub fn pin_meters(song: &mut Song, mut ticks: Vec<i64>) {
        ticks.sort();
        ticks.dedup();
        let mut pins: Vec<Marker> = Vec::new();
        for t in ticks {
            if t < 0 { continue; }
            let mut found = false;
            for m in song.markers().iter_mut() {
                if m.is_signature() && m.tick == t {
                    found = true;
                    if !is_pin(m) {
                        m.name = format!("{}{}", PIN_MARK, m.name);
                    }
                }
            }
            if found { continue; }
            let sig = markerplan::markers::signature_at(song, t);
            let mut m = Marker::default();
            m.tick = t;
            m.name = PIN_MARK.to_string();
            m.numerator = sig.0;
            m.denominator = sig.1;
            pins.push(m);
        }
        for m in pins {
            song.add_marker(m);
        }
    }

    pub fn settle_meters(song: &mut Song) {
        let mut list = std::mem::take(song.markers());
        list.sort_by(|a, b| a.tick.cmp(&b.tick).then_with(|| (a.is_signature() as u8).cmp(&(b.is_signature() as u8))));
        let mut current = (song.beats_per_bar.max(1), meter_unit(song.beat_unit));
        let mut out: Vec<Marker> = Vec::with_capacity(list.len());
        for i in 0..list.len() {
            let mut m = list[i].clone();
            if !m.is_signature() {
                out.push(m);
                continue;
            }
            if is_pin(&m) {
                let t = m.tick;
                let other = list.iter().any(|x| x.is_signature() && x.tick == t && !is_pin(x));
                let twin = out.iter().any(|x| x.is_signature() && x.tick == t);
                if other || twin || (m.numerator, m.denominator) == current {
                    continue;
                }
                // strip the pin mark (first char)
                m.name = m.name.chars().skip(1).collect();
                if m.name.is_empty() {
                    m.name = format!("{}/{}", m.numerator, m.denominator);
                }
            }
            current = (m.numerator, m.denominator);
            out.push(m);
        }
        *song.markers() = out;
    }

    pub fn keep_copy_markers(list: &mut Vec<Marker>) {
        list.retain(|m| m.is_signature() || m.action == Marker::NONE || m.action == Marker::KEY_SCALE);
    }

    pub fn valid(song: &Song, index: i32) -> bool { index >= 0 && (index as usize) < song.sections_ref().len() }

    pub fn boundary_before(song: &Song, before: i32) -> i64 {
        let list = song.sections_ref();
        if list.is_empty() { return 0; }
        if before >= 0 && (before as usize) < list.len() { list[before as usize].start } else { list.last().unwrap().end() }
    }

    pub fn insert_entry(song: &mut Song, s: SongSection) {
        let list = song.sections();
        list.push(s);
        list.sort_by_key(|a| a.start);
    }

    // A copy of section `index`'s content at `at` (what is there moves right); the new section's index.
    pub fn copy_to(song: &mut Song, index: i32, at: i64) -> i32 {
        if !valid(song, index) || at < 0 { return -1; }
        let s = song.sections_ref()[index as usize].clone();
        pin_meters(song, vec![s.start, s.end(), at]);
        let mut time = arrangeops::copy_time(song, s.start, s.end());
        keep_copy_markers(&mut time.markers);
        trackclips::make_copies_unique(song, &mut time.clips);
        arrangeops::paste_time(song, at, &time);
        let mut copy = s.clone();
        copy.start = at;
        copy.uid = new_uid(song.sections_ref());
        let uid = copy.uid;
        insert_entry(song, copy);
        settle_meters(song);
        index_of_uid(song.sections_ref(), uid)
    }
}

pub fn r#move(song: &mut Song, index: i32, before: i32) -> bool {
    let n = song.sections_ref().len() as i32;
    let before = before.clamp(0, n);
    if !detail::valid(song, index) || before == index || before == index + 1 { return false; }
    let s = song.sections_ref()[index as usize].clone();
    let mut at = detail::boundary_before(song, before);
    detail::pin_meters(song, vec![s.start, s.end(), at]);
    let time = arrangeops::copy_time(song, s.start, s.end());
    arrangeops::delete_time(song, s.start, s.end()); // (its section goes with its time)
    if at >= s.end() { at -= s.length; }
    arrangeops::paste_time(song, at, &time);
    let mut moved = s;
    moved.start = at;
    detail::insert_entry(song, moved);
    detail::settle_meters(song);
    true
}

pub fn copy(song: &mut Song, index: i32, before: i32) -> i32 {
    if !detail::valid(song, index) { return -1; }
    let before = before.clamp(0, song.sections_ref().len() as i32);
    detail::copy_to(song, index, detail::boundary_before(song, before))
}

pub fn duplicate(song: &mut Song, index: i32) -> i32 {
    if !detail::valid(song, index) { return -1; }
    let at = song.sections_ref()[index as usize].end();
    detail::copy_to(song, index, at)
}

// The Playlist clips that reach into section `index` (indices into song.playlist).
pub fn clips_in(song: &Song, index: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if !detail::valid(song, index) { return out; }
    let s = &song.sections_ref()[index as usize];
    for (i, c) in song.playlist.iter().enumerate() {
        if c.length > 0 && c.start < s.end() && c.end() > s.start {
            out.push(i as i32);
        }
    }
    out
}

pub fn clear(song: &mut Song, index: i32) -> bool {
    if clips_in(song, index).is_empty() { return false; }
    let s = song.sections_ref()[index as usize].clone();
    let mut out: Vec<Clip> = Vec::with_capacity(song.playlist.size() + 4);
    let playlist = song.playlist.iter().cloned().collect::<Vec<_>>();
    for c in &playlist {
        if c.length <= 0 || c.end() <= s.start || c.start >= s.end() {
            out.push(c.clone());
            continue;
        }
        if let Some(mut head) = arrangeops::cropped(c, i64::MIN / 4, s.start) {
            head.crossfade_in = c.crossfade_in;
            out.push(head);
        }
        if let Some(mut tail) = arrangeops::cropped(c, s.end(), i64::MAX / 4) {
            tail.crossfade_out = c.crossfade_out;
            out.push(tail);
        }
    }
    out.sort_by_key(|c| c.start);
    *song.playlist.edit() = out;
    true
}

pub fn remove(song: &mut Song, index: i32, close_gap: bool) -> bool {
    if !detail::valid(song, index) { return false; }
    let s = song.sections_ref()[index as usize].clone();
    if !close_gap {
        song.sections().remove(index as usize);
        return true;
    }
    detail::pin_meters(song, vec![s.start, s.end()]);
    arrangeops::delete_time(song, s.start, s.end());
    detail::settle_meters(song);
    true
}

pub fn resize(song: &mut Song, index: i32, end: i64) -> bool {
    if !detail::valid(song, index) { return false; }
    let s_start = song.sections_ref()[index as usize].start;
    let mut end = nearest_bar(song, end).max(bars_after(song, s_start, 1));
    let next_start = if (index + 1) < song.sections_ref().len() as i32 { Some(song.sections_ref()[(index + 1) as usize].start) } else { None };
    if let Some(ns) = next_start { end = end.min(ns); }
    let s = &mut song.sections()[index as usize];
    if end - s.start == s.length || end <= s.start { return false; }
    s.length = end - s.start;
    true
}

pub fn replace(song: &mut Song, source: i32, target: i32) -> bool {
    if !detail::valid(song, source) || !detail::valid(song, target) || source == target { return false; }
    let src = song.sections_ref()[source as usize].clone();
    let dst = song.sections_ref()[target as usize].clone();
    detail::pin_meters(song, vec![src.start, src.end(), dst.start, dst.end()]);
    let mut time = arrangeops::copy_time(song, src.start, src.end());
    detail::keep_copy_markers(&mut time.markers);
    trackclips::make_copies_unique(song, &mut time.clips);
    arrangeops::delete_time(song, dst.start, dst.end()); // (the target's section goes with its time)
    arrangeops::paste_time(song, dst.start, &time);
    let mut replaced = dst;
    replaced.length = src.length;
    detail::insert_entry(song, replaced);
    detail::settle_meters(song);
    true
}

pub fn swap(song: &mut Song, a: i32, b: i32) -> bool {
    if !detail::valid(song, a) || !detail::valid(song, b) || a == b { return false; }
    let (mut a, mut b) = (a, b);
    if a > b { std::mem::swap(&mut a, &mut b); }
    let uid_a = song.sections_ref()[a as usize].uid;
    let after_uid = if b + 1 < song.sections_ref().len() as i32 { song.sections_ref()[(b + 1) as usize].uid } else { 0 };
    if !r#move(song, b, a) { return false; }
    if b == a + 1 { return true; }
    let at = index_of_uid(song.sections_ref(), uid_a);
    let before = if after_uid != 0 { index_of_uid(song.sections_ref(), after_uid) } else { song.sections_ref().len() as i32 };
    r#move(song, at, before)
}

// --- sections and markers --------------------------------------------------------------------------------------------

pub fn from_markers(song: &mut Song) -> i32 {
    let mut plain: Vec<Marker> = song.markers_ref().iter().filter(|m| is_plain_marker(m)).cloned().collect();
    plain.sort_by_key(|m| m.tick);
    let song_end = song.song_length();
    let mut made = 0;
    for i in 0..plain.len() {
        let from = song.bar_at(plain[i].tick.max(0)).tick;
        let to = if i + 1 < plain.len() {
            song.bar_at(plain[i + 1].tick.max(0)).tick
        } else {
            let last = song.bar_at((song_end - 1).max(0));
            let end = if song_end > from { last.tick + last.length } else { 0 };
            end.max(bars_after(song, from, DEFAULT_BARS))
        };
        if to <= from { continue; }
        if add_range(song, from, to, &plain[i].name) >= 0 { made += 1; }
    }
    made
}

pub fn to_markers(song: &mut Song) -> i32 {
    let list = song.sections_ref().to_vec();
    let mut made = 0;
    for s in &list {
        let exists = song.markers_ref().iter().any(|m| is_plain_marker(m) && m.tick == s.start && m.name == s.name);
        if !exists {
            song.add_marker(Marker { tick: s.start, name: s.name.clone(), numerator: 0, denominator: 4, ..Default::default() });
            made += 1;
        }
    }
    made
}

// --- scenes from sections (the Clip-launch layout) -------------------------------------------------------------------

pub fn create_scenes(song: &mut Song) -> i32 {
    let list = song.sections_ref().to_vec();
    if list.is_empty() { return -1; }
    let fresh = song.clip_grid.as_ref().map(|g| g.clips.is_empty()).unwrap_or(true);
    let _ = cliplauncher::ensure_grid(song);
    let mut first: i32 = if fresh { 0 } else { song.clip_grid.as_ref().unwrap().scenes.len() as i32 };
    if !fresh {
        let grid = song.clip_grid.as_ref().unwrap();
        for c in &grid.clips {
            if c.grid_slot >= 0 && (c.grid_slot as usize) < grid.slots.len() {
                first = first.max(grid.slots[c.grid_slot as usize].scene + 1);
            }
        }
    }
    if first + (list.len() as i32) > cliplauncher::MAX_SCENES { return -1; }
    let mut tracks = song.playlist_tracks.len() as i32;
    for c in song.playlist.iter() {
        tracks = tracks.max(c.track + 1);
    }
    for k in 0..list.len() {
        let s = list[k].clone();
        let row = first + k as i32;
        {
            let g = song.clip_grid.as_mut().unwrap();
            while (g.scenes.len() as i32) <= row { g.scenes.push(Default::default()); }
            g.scenes[row as usize] = Default::default();
            g.scenes[row as usize].name = s.name.clone();
            g.scenes[row as usize].colour = colour_of(&list, k as i32);
        }
        let mut t = 0;
        while t < tracks && t < cliplauncher::MAX_TRACKS {
            cliplauncher::clear_clip(song, t, row);
            let mut best: Option<Clip> = None;
            let mut most: i64 = 0;
            for c in song.playlist.iter() {
                if c.track != t || (c.kind != ClipKind::Pattern && c.kind != ClipKind::Audio) || c.muted { continue; }
                let overlap = c.end().min(s.end()) - c.start.max(s.start);
                if overlap > most {
                    most = overlap;
                    best = Some(c.clone());
                }
            }
            if let Some(best) = best {
                if let Some(piece) = arrangeops::cropped(&best, s.start, s.end()) {
                    let mut one = vec![piece];
                    trackclips::make_copies_unique(song, &mut one);
                    sessionops::put_clip(song, one.remove(0), t, row);
                }
            }
            t += 1;
        }
    }
    first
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

    fn clip(track: i32, pattern: i32, start: i64, length: i64, offset: i64) -> super::super::clip::Clip {
        super::super::clip::Clip {
            kind: super::super::clip::ClipKind::Pattern,
            pattern,
            track,
            start,
            length,
            offset,
            ..Default::default()
        }
    }

    fn three_sections() -> Song {
        use super::super::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
        use super::super::links::AutomationLane;
        use super::super::marker::Marker as M;
        let bar = bar();
        let mut song = Song::default();
        song.bpm = 120.0;
        song.mixer = Song::default_mixer(2).into();
        song.playlist_tracks = vec![Default::default(), Default::default()].into();
        song.patterns = vec![Default::default(), Default::default(), Default::default()].into();
        for i in 0..3 { song.patterns[i].name = format!("P{i}"); }
        song.playlist.edit().extend([clip(0, 0, 0, 2 * bar, 0), clip(1, 0, 0, 6 * bar, 0), clip(0, 1, 2 * bar, 2 * bar, 0), clip(0, 2, 4 * bar, 2 * bar, 0)]);
        let mut a = Automation::default();
        a.name = "Vol".into();
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, slot: 0, param: 0 };
        a.points = vec![
            AutomationPoint { tick: 0, value: 0.1, ..Default::default() },
            AutomationPoint { tick: 2 * bar - 1, value: 0.1, ..Default::default() },
            AutomationPoint { tick: 2 * bar, value: 0.5, ..Default::default() },
            AutomationPoint { tick: 4 * bar - 1, value: 0.5, ..Default::default() },
            AutomationPoint { tick: 4 * bar, value: 0.9, ..Default::default() },
            AutomationPoint { tick: 6 * bar, value: 0.9, ..Default::default() },
        ].into();
        song.automations.edit().push(a);
        song.playlist_tracks[0].lanes.push(AutomationLane { automation: 0, height: 0 });
        song.add_marker(M { tick: 3 * bar, name: "Hook".into(), numerator: 0, denominator: 4, ..Default::default() });
        *song.sections() = vec![
            SongSection { start: 0, length: 2 * bar, name: "A".into(), colour: 0, uid: 1 },
            SongSection { start: 2 * bar, length: 2 * bar, name: "B".into(), colour: 0, uid: 2 },
            SongSection { start: 4 * bar, length: 2 * bar, name: "C".into(), colour: 0, uid: 3 },
        ];
        song
    }

    fn at(song: &Song, track: i32, start: i64) -> Option<&super::super::clip::Clip> {
        song.playlist.iter().find(|c| c.track == track && c.start == start)
    }

    #[test]
    fn sections190ol_move_swaps_clips_lanes_and_markers_tick_exact() {
        let bar = bar();
        let original = three_sections();
        let mut song = three_sections();
        assert!(!r#move(&mut song, 1, 1));
        assert!(!r#move(&mut song, 1, 2));
        assert_eq!(song.playlist, original.playlist);
        assert_eq!(song.sections_ref(), original.sections_ref());
        assert_eq!(song.markers_ref(), original.markers_ref());
        assert_eq!(song.automations, original.automations);

        assert!(r#move(&mut song, 1, 0));
        assert_eq!(names(&song), "BAC");
        assert!(contiguous(&song));
        assert_eq!(song.sections_ref()[0].uid, 2);
        assert_eq!(song.sections_ref()[1].uid, 1);
        let a0 = at(&song, 0, 0).unwrap();
        assert_eq!(a0.pattern, 1); assert_eq!(a0.length, 2 * bar);
        assert_eq!(at(&song, 0, 2 * bar).unwrap().pattern, 0);
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 2);
        let t0 = at(&song, 1, 0).unwrap();
        assert_eq!(t0.offset, 2 * bar); assert_eq!(t0.length, 2 * bar);
        let t2 = at(&song, 1, 2 * bar).unwrap();
        assert_eq!(t2.offset, 0); assert_eq!(t2.length, 2 * bar);
        assert_eq!(at(&song, 1, 4 * bar).unwrap().offset, 4 * bar);
        assert_eq!(song.playlist.size(), 6);
        assert_eq!(song.song_length(), original.song_length());
        assert_eq!(song.markers_ref().len(), 1);
        assert_eq!(song.markers_ref()[0].tick, bar);
        assert_eq!(song.markers_ref()[0].name, "Hook");
        let lane = &song.automations[0];
        for t in [1_i64, bar, 2 * bar - 2] { assert!((lane.value_at(t as f64) - 0.5).abs() < 1e-6); }
        for t in [2 * bar + 1, 3 * bar, 4 * bar - 2] { assert!((lane.value_at(t as f64) - 0.1).abs() < 1e-6); }
        assert!((lane.value_at((5 * bar) as f64) - 0.9).abs() < 1e-6);

        assert!(r#move(&mut song, 2, 0));
        assert_eq!(names(&song), "CBA"); assert!(contiguous(&song));
        assert!(r#move(&mut song, 0, 3));
        assert_eq!(names(&song), "BAC"); assert!(contiguous(&song));
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 2);
        assert!((song.automations[0].value_at((5 * bar) as f64) - 0.9).abs() < 1e-6);
        assert_eq!(song.song_length(), original.song_length());
    }

    #[test]
    fn sections190ol_copy_duplicate_remove_clear_resize() {
        let bar = bar();
        let original = three_sections();
        let mut song = three_sections();
        assert_eq!(copy(&mut song, 0, 2), 2);
        assert_eq!(names(&song), "ABAC"); assert!(contiguous(&song));
        assert_eq!(song.song_length(), original.song_length() + 2 * bar);
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 0);
        assert_eq!(at(&song, 0, 6 * bar).unwrap().pattern, 2);
        let t4 = at(&song, 1, 4 * bar).unwrap();
        assert_eq!(t4.offset, 0);
        assert_eq!(at(&song, 1, 6 * bar).unwrap().offset, 4 * bar);
        assert!((song.automations[0].value_at((5 * bar) as f64) - 0.1).abs() < 1e-6);
        assert!((song.automations[0].value_at((7 * bar) as f64) - 0.9).abs() < 1e-6);
        assert_ne!(song.sections_ref()[2].uid, song.sections_ref()[0].uid);

        let mut song = three_sections();
        assert_eq!(duplicate(&mut song, 1), 2);
        assert_eq!(names(&song), "ABBC");
        assert_eq!(song.song_length(), original.song_length() + 2 * bar);
        assert_eq!(song.markers_ref().len(), 2);
        assert_eq!(song.markers_ref()[1].tick, 5 * bar);
        assert_eq!(song.markers_ref()[1].name, "Hook");
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 1);
        assert_eq!(at(&song, 0, 6 * bar).unwrap().pattern, 2);

        let mut song = three_sections();
        assert!(remove(&mut song, 1, true));
        assert_eq!(names(&song), "AC"); assert!(contiguous(&song));
        assert_eq!(song.song_length(), original.song_length() - 2 * bar);
        assert!(song.markers_ref().is_empty());
        assert_eq!(at(&song, 0, 2 * bar).unwrap().pattern, 2);

        let mut song = three_sections();
        assert!(remove(&mut song, 1, false));
        assert_eq!(names(&song), "AC");
        assert_eq!(song.playlist, original.playlist);
        assert_eq!(song.markers_ref(), original.markers_ref());

        let mut song = three_sections();
        assert_eq!(clips_in(&song, 1).len(), 2);
        assert!(clear(&mut song, 1));
        assert_eq!(names(&song), "ABC");
        assert!(at(&song, 0, 2 * bar).is_none());
        assert_eq!(at(&song, 1, 0).unwrap().length, 2 * bar);
        let t4 = at(&song, 1, 4 * bar).unwrap();
        assert_eq!(t4.offset, 4 * bar);
        assert_eq!(song.song_length(), original.song_length());
        assert!(clips_in(&song, 1).is_empty());
        assert!(!clear(&mut song, 1));

        let mut song = three_sections();
        assert!(!resize(&mut song, 0, 3 * bar));
        assert!(resize(&mut song, 2, 9 * bar));
        assert_eq!(song.sections_ref()[2].length, 5 * bar);
        assert_eq!(song.playlist, original.playlist);
        assert!(resize(&mut song, 2, 4 * bar));
        assert_eq!(song.sections_ref()[2].length, bar);
    }

    #[test]
    fn sections190ol_replace_swap_and_meters() {
        let bar = bar();
        let original = three_sections();
        let mut song = three_sections();
        assert!(replace(&mut song, 0, 2));
        assert_eq!(names(&song), "ABC"); assert!(contiguous(&song));
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 0);
        assert_eq!(at(&song, 1, 4 * bar).unwrap().offset, 0);
        assert!((song.automations[0].value_at((5 * bar) as f64) - 0.1).abs() < 1e-6);

        let mut song = three_sections();
        assert!(swap(&mut song, 0, 2));
        assert_eq!(names(&song), "CBA"); assert!(contiguous(&song));
        assert_eq!(at(&song, 0, 0).unwrap().pattern, 2);
        assert_eq!(at(&song, 0, 2 * bar).unwrap().pattern, 1);
        assert_eq!(at(&song, 0, 4 * bar).unwrap().pattern, 0);
        assert_eq!(song.markers_ref().len(), 1);
        assert_eq!(song.markers_ref()[0].tick, 3 * bar);

        let mut song = three_sections();
        assert!(swap(&mut song, 1, 0));
        assert_eq!(names(&song), "BAC");

        // 7/8 section keeps its meter when moved to front, and 4/4 after stays 4/4.
        let mut meter = Song::default();
        meter.bpm = 120.0;
        meter.patterns.resize(1, Default::default());
        let seven = 7 * super::super::meter::PPQ as i64 / 2;
        meter.add_marker(Marker { tick: 8 * super::super::meter::PPQ as i64, name: "7/8".into(), numerator: 7, denominator: 8, ..Default::default() });
        meter.add_marker(Marker { tick: 8 * super::super::meter::PPQ as i64 + 2 * seven, name: "4/4".into(), numerator: 4, denominator: 4, ..Default::default() });
        *meter.sections() = vec![
            SongSection { start: 0, length: 2 * bar, name: "A".into(), colour: 0, uid: 1 },
            SongSection { start: 2 * bar, length: 2 * seven, name: "B".into(), colour: 0, uid: 2 },
            SongSection { start: 2 * bar + 2 * seven, length: 2 * bar, name: "C".into(), colour: 0, uid: 3 },
        ];
        assert!(r#move(&mut meter, 1, 0));
        assert_eq!(names(&meter), "BAC");
        let bars = meter.bars_between(0, 2 * seven + 4 * bar);
        assert_eq!(bars.len(), 6);
        assert_eq!(bars[0].length, seven);
        assert_eq!(bars[1].length, seven);
        assert_eq!(bars[2].tick, 2 * seven);
        assert_eq!(bars[2].length, bar);
        assert_eq!(bars[5].length, bar);
        assert_eq!(bars[5].number, 6);
        assert!(!meter.markers_ref().iter().any(|m| m.name.contains('\u{0001}')));

        assert!(r#move(&mut meter, 0, 2));
        assert_eq!(names(&meter), "ABC");
        let back = meter.bars_between(0, 4 * bar + 2 * seven);
        assert_eq!(back.len(), 6);
        assert_eq!(back[0].length, bar);
        assert_eq!(back[2].length, seven);
        assert_eq!(back[4].length, bar);
        assert_eq!(meter.markers_ref().iter().filter(|m| m.is_signature() && m.tick == 0).count(), 0);
    }

    #[test]
    fn sections190ol_markers_and_scenes() {
        let bar = bar();
        let mut song = three_sections();
        let (with, _) = markers_with_sections(song.markers_ref(), song.sections_ref());
        assert_eq!(with.len(), 4);
        assert_eq!(with[0].name, "A");
        assert_eq!(with[2].name, "Hook");
        assert_eq!(with[3].tick, 4 * bar);

        let mut marked = three_sections();
        assert_eq!(to_markers(&mut marked), 3);
        assert_eq!(to_markers(&mut marked), 0);
        assert_eq!(marked.markers_ref().len(), 4);
        marked.sections().clear();
        assert_eq!(from_markers(&mut marked), 4);
        assert_eq!(marked.sections_ref().len(), 4);
        assert_eq!(marked.sections_ref()[1].name, "B");
        assert_eq!(marked.sections_ref()[2].name, "Hook");
        assert_eq!(marked.sections_ref()[2].length, bar);

        // Clip-launch: 3 sections -> 3 scenes named after them.
        let mut grid = three_sections();
        assert_eq!(create_scenes(&mut grid), 0);
        assert!(grid.clip_grid.is_some());
        let g = grid.clip_grid.as_ref().unwrap();
        assert!(g.scenes.len() >= 3);
        assert_eq!(g.scenes[1].name, "B");
        assert_eq!(g.scenes[2].colour, PALETTE[2]);
        let b0 = super::super::cliplauncher::clip_at(g, 0, 1).unwrap();
        let b1 = super::super::cliplauncher::clip_at(g, 1, 1).unwrap();
        assert_eq!(b0.pattern, 1); assert_eq!(b0.length, 2 * bar);
        assert_eq!(b1.pattern, 0); assert_eq!(b1.offset, 2 * bar); assert_eq!(b1.length, 2 * bar);
        // a second run adds after the scenes in use
        assert_eq!(create_scenes(&mut grid), 3);
        let g = grid.clip_grid.as_ref().unwrap();
        assert_eq!(g.scenes[5].name, "C");

        let mut none = Song::default();
        assert_eq!(create_scenes(&mut none), -1);
        assert!(none.clip_grid.is_none());
    }
}

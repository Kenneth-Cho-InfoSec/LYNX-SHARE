//! FL's legacy Pattern Blocks. Port of `core/PatternBlocks.{h,cpp}` (the parts that need no Rack /
//! Playlist-track editing helpers).
//!
//! An opt-in section of the Playlist with one row per pattern, where a click places a whole
//! instance of that row's pattern on a bar. A block is (pattern, bar start) and always plays its
//! whole pattern. Playback and export turn them into plain pattern clips (`expand_song`).

use super::clip::{Clip, ClipKind};
use super::project::PatternBlock;
use super::song::Song;

// The track the clips made from blocks carry: no Playlist track.
pub const BLOCK_TRACK: i32 = -1;

fn before(a: &PatternBlock, b: &PatternBlock) -> bool {
    if a.pattern != b.pattern {
        a.pattern < b.pattern
    } else {
        a.start < b.start
    }
}

fn order(a: &PatternBlock, b: &PatternBlock) -> std::cmp::Ordering {
    a.pattern.cmp(&b.pattern).then(a.start.cmp(&b.start))
}

// [first, last) of row `pattern` in a normalized list.
fn row_range(blocks: &[PatternBlock], pattern: i32) -> (usize, usize) {
    let lo = blocks.partition_point(|b| before(b, &PatternBlock { pattern, start: i64::MIN, muted: false }));
    let hi = blocks.partition_point(|b| before(b, &PatternBlock { pattern: pattern + 1, start: i64::MIN, muted: false }));
    (lo, hi)
}

fn valid_pattern(song: &Song, pattern: i32) -> bool {
    pattern >= 0 && pattern < song.patterns.len() as i32
}

// Removes every block whose played span meets [from, to]: of row `pattern`, or of any row when -1.
fn erase_span(song: &mut Song, pattern: i32, from_tick: i64, to_tick: i64) -> i32 {
    let (from, to) = if to_tick < from_tick { (to_tick, from_tick) } else { (from_tick, to_tick) };
    let mut gone = Vec::new();
    if pattern < 0 {
        for i in 0..song.blocks.len() {
            if song.blocks[i].start <= to && from < played_end(song, &song.blocks, i) {
                gone.push(i);
            }
        }
    } else {
        let (first, last) = row_range(&song.blocks, pattern);
        for i in first..last {
            if song.blocks[i].start <= to && from < played_end(song, &song.blocks, i) {
                gone.push(i);
            }
        }
    }
    for i in gone.iter().rev() {
        song.blocks.remove(*i);
    }
    gone.len() as i32
}

pub fn length_of(song: &Song, pattern: i32) -> i64 {
    if valid_pattern(song, pattern) {
        song.patterns[pattern as usize].effective_length(song.meter())
    } else {
        0
    }
}

pub fn active(song: &Song) -> bool {
    song.pattern_blocks_on && !song.blocks.is_empty()
}

pub fn normalize(blocks: &mut Vec<PatternBlock>, pattern_count: i32) {
    blocks.retain(|b| b.pattern >= 0 && b.pattern < pattern_count && b.start >= 0);
    blocks.sort_by(order);
    // one block per (pattern, start), whatever its mute
    blocks.dedup_by(|a, b| a.pattern == b.pattern && a.start == b.start);
}

pub fn played_end(song: &Song, blocks: &[PatternBlock], index: usize) -> i64 {
    if index >= blocks.len() {
        return 0;
    }
    let b = &blocks[index];
    let mut stop = b.start + length_of(song, b.pattern);
    if index + 1 < blocks.len() && blocks[index + 1].pattern == b.pattern {
        stop = stop.min(blocks[index + 1].start);
    }
    stop
}

pub fn block_at(song: &Song, pattern: i32, tick: i64) -> i32 {
    let (first, last) = row_range(&song.blocks, pattern);
    for i in first..last {
        if song.blocks[i].start > tick {
            break;
        }
        if tick < played_end(song, &song.blocks, i) {
            return i as i32;
        }
    }
    -1
}

pub fn snap_to_bar(song: &Song, tick: i64) -> i64 {
    song.bar_at(tick.max(0)).tick
}

pub fn fits(song: &Song, pattern: i32, start: i64) -> bool {
    let length = length_of(song, pattern);
    if length <= 0 || start < 0 {
        return false;
    }
    let (first, last) = row_range(&song.blocks, pattern);
    for i in first..last {
        if song.blocks[i].start < start + length && start < played_end(song, &song.blocks, i) {
            return false;
        }
    }
    true
}

pub fn place(song: &mut Song, pattern: i32, tick: i64) -> bool {
    let start = snap_to_bar(song, tick);
    if !valid_pattern(song, pattern) || !fits(song, pattern, start) {
        return false;
    }
    let block = PatternBlock { pattern, start, muted: false };
    let at = song.blocks.partition_point(|b| before(b, &block));
    song.blocks.insert(at, block);
    true
}

pub fn paint_range(song: &mut Song, pattern: i32, from_tick: i64, to_tick: i64) -> i32 {
    if !valid_pattern(song, pattern) {
        return 0;
    }
    let (from_tick, to_tick) = if to_tick < from_tick { (to_tick, from_tick) } else { (from_tick, to_tick) };
    let from_tick = from_tick.max(0);
    let to_tick = to_tick.max(0);
    let mut placed = 0;
    let mut bar = song.bar_at(from_tick);
    // every bar from the one under from_tick to the one under to_tick
    while bar.tick <= to_tick && bar.length > 0 {
        if place(song, pattern, bar.tick) {
            placed += 1;
        }
        bar = song.bar_at(bar.tick + bar.length);
    }
    placed
}

pub fn erase(song: &mut Song, pattern: i32, tick: i64) -> bool {
    let index = block_at(song, pattern, tick);
    if index < 0 {
        return false;
    }
    song.blocks.remove(index as usize);
    true
}

pub fn move_block(song: &mut Song, pattern: i32, from_tick: i64, to_tick: i64) -> i64 {
    let index = block_at(song, pattern, from_tick);
    if index < 0 {
        return -1;
    }
    let index = index as usize;
    let start = song.blocks[index].start;
    let to = snap_to_bar(song, to_tick.max(0));
    if to == start {
        return start;
    }
    let block = song.blocks[index].clone();
    song.blocks.remove(index); // out first, so it never collides with itself
    if !fits(song, pattern, to) {
        let at = song.blocks.partition_point(|b| before(b, &block));
        song.blocks.insert(at, block);
        return start;
    }
    let mut moved = block; // (its mute goes with it)
    moved.start = to;
    let at = song.blocks.partition_point(|b| before(b, &moved));
    song.blocks.insert(at, moved);
    to
}

pub fn erase_range(song: &mut Song, pattern: i32, from_tick: i64, to_tick: i64) -> i32 {
    if pattern < 0 {
        // rows are never negative: keep the old contract (no row, nothing erased)
        return 0;
    }
    erase_span(song, pattern, from_tick, to_tick)
}

pub fn erase_any_row(song: &mut Song, from_tick: i64, to_tick: i64) -> i32 {
    erase_span(song, -1, from_tick, to_tick)
}

pub fn any_in_range(song: &Song, pattern: i32, from_tick: i64, to_tick: i64) -> bool {
    if pattern < 0 {
        return false;
    }
    let (from, to) = if to_tick < from_tick { (to_tick, from_tick) } else { (from_tick, to_tick) };
    let (first, last) = row_range(&song.blocks, pattern);
    (first..last).any(|i| song.blocks[i].start <= to && from < played_end(song, &song.blocks, i))
}

pub fn grab_offset(song: &Song, pattern: i32, tick: i64) -> i64 {
    let index = block_at(song, pattern, tick);
    if index < 0 {
        0
    } else {
        (snap_to_bar(song, tick) - song.blocks[index as usize].start).max(0)
    }
}

pub fn drag_target(song: &Song, tick: i64, grab_offset: i64) -> i64 {
    snap_to_bar(song, (snap_to_bar(song, tick.max(0)) - grab_offset.max(0)).max(0))
}

pub fn blocks_in_range(song: &Song, pattern: i32, from_tick: i64, to_tick: i64) -> Vec<usize> {
    let (from, to) = if to_tick < from_tick { (to_tick, from_tick) } else { (from_tick, to_tick) };
    let (first, last) = if pattern >= 0 { row_range(&song.blocks, pattern) } else { (0, song.blocks.len()) };
    (first..last).filter(|&i| song.blocks[i].start <= to && from < played_end(song, &song.blocks, i)).collect()
}

pub fn set_muted(song: &mut Song, index: usize, muted: bool) -> bool {
    if index >= song.blocks.len() || song.blocks[index].muted == muted {
        return false;
    }
    song.blocks[index].muted = muted;
    true
}

pub fn in_area(song: &Song, row_from: i32, row_to: i32, from_tick: i64, to_tick: i64) -> Vec<PatternBlock> {
    let (row_from, row_to) = if row_to < row_from { (row_to, row_from) } else { (row_from, row_to) };
    let mut out = Vec::new();
    let mut row = row_from.max(0);
    while row <= row_to && row < song.patterns.len() as i32 {
        for i in blocks_in_range(song, row, from_tick, to_tick) {
            out.push(song.blocks[i].clone());
        }
        row += 1;
    }
    out
}

pub fn contains(list: &[PatternBlock], b: &PatternBlock) -> bool {
    list.iter().any(|x| x.pattern == b.pattern && x.start == b.start)
}

pub fn index_of(song: &Song, b: &PatternBlock) -> i32 {
    let (first, last) = row_range(&song.blocks, b.pattern);
    for i in first..last {
        if song.blocks[i].start == b.start {
            return i as i32;
        }
    }
    -1
}

pub fn move_group(song: &mut Song, group: &[PatternBlock], delta: i64) -> Option<Vec<PatternBlock>> {
    if group.is_empty() {
        return None;
    }
    // the blocks themselves, as they are now (their mute included)
    let mut moving = Vec::new();
    for g in group {
        let i = index_of(song, g);
        if i < 0 {
            return None;
        }
        moving.push(song.blocks[i as usize].clone());
    }
    let mut moved = Vec::new();
    for mut b in moving.clone() {
        if b.start + delta < 0 {
            return None; // (the group keeps its shape: nothing goes before bar 1)
        }
        b.start = snap_to_bar(song, b.start + delta);
        moved.push(b);
    }
    let saved = song.blocks.clone();
    song.blocks.retain(|b| !contains(&moving, b));
    for b in &moved {
        if !fits(song, b.pattern, b.start) {
            song.blocks = saved;
            return None;
        }
        let at = song.blocks.partition_point(|x| before(x, b));
        song.blocks.insert(at, b.clone());
    }
    Some(moved)
}

// The blocks of the current arrangement as pattern clips on BLOCK_TRACK, in block order.
pub fn as_clips(song: &Song) -> Vec<Clip> {
    let mut out = Vec::with_capacity(song.blocks.len());
    for i in 0..song.blocks.len() {
        let b = &song.blocks[i];
        if !valid_pattern(song, b.pattern) {
            continue;
        }
        let length = played_end(song, &song.blocks, i) - b.start;
        if length > 0 {
            out.push(Clip {
                kind: ClipKind::Pattern,
                pattern: b.pattern,
                track: BLOCK_TRACK,
                start: b.start,
                length,
                muted: b.muted,
                ..Default::default()
            });
        }
    }
    out
}

pub fn end(song: &Song) -> i64 {
    if !active(song) {
        return 0;
    }
    (0..song.blocks.len()).map(|i| played_end(song, &song.blocks, i)).max().unwrap_or(0)
}

// For playback / export copies: when active, appends the blocks to the playlist as clips; then clears
// every block list and the option, so the copy holds plain clips only.
pub fn expand_song(song: &mut Song) {
    if active(song) {
        let clips = as_clips(song);
        song.playlist.extend(clips);
        song.playlist.edit().sort_by_key(|c| c.start);
    }
    song.pattern_blocks_on = false;
    song.for_each_block_list(|list| list.clear());
}

// Pattern list edits (keep the blocks of every arrangement on their pattern):
pub fn remove_pattern(song: &mut Song, index: i32) {
    song.for_each_block_list(|list| {
        list.retain(|b| b.pattern != index);
        for b in list.iter_mut() {
            if b.pattern > index {
                b.pattern -= 1;
            }
        }
    });
}

pub fn shift_patterns(song: &mut Song, index: i32, delta: i32) {
    song.for_each_block_list(|list| {
        for b in list.iter_mut() {
            if b.pattern >= index {
                b.pattern += delta;
            }
        }
    });
}

pub fn swap_patterns(song: &mut Song, a: i32, b: i32) {
    let count = song.patterns.len() as i32;
    song.for_each_block_list(|list| {
        for x in list.iter_mut() {
            x.pattern = if x.pattern == a { b } else if x.pattern == b { a } else { x.pattern };
        }
        normalize(list, count);
    });
}

// (Sections is not imported here; the re-export keeps the module's public surface stable when it lands.)

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::meter::PPQ;
    use crate::song::pattern::Pattern;

    #[test]
    fn blocks_play_their_pattern_and_snap_to_bars() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        assert!(!active(&s));
        s.pattern_blocks_on = true;
        assert!(place(&mut s, 0, 10));
        assert!(active(&s));
        assert_eq!(s.blocks[0].start, 0);
        assert_eq!(length_of(&s, 0), s.meter().bar());
        assert_eq!(end(&s), s.meter().bar());
        assert!(!fits(&s, 0, 0));
        assert!(fits(&s, 0, s.meter().bar()));
        assert_eq!(block_at(&s, 0, 1), 0);
        assert_eq!(block_at(&s, 0, s.meter().bar()), -1);
        assert!(erase(&mut s, 0, 0));
        assert!(!erase(&mut s, 0, 0));
        assert!(s.blocks.is_empty());
    }

    #[test]
    fn blocks_expand_into_clips_and_follow_pattern_edits() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        s.pattern_blocks_on = true;
        place(&mut s, 0, 0);
        let bar = s.meter().bar();
        place(&mut s, 0, bar);
        assert_eq!(as_clips(&s).len(), 2);
        remove_pattern(&mut s, 0);
        assert!(s.blocks.is_empty());
        let _ = PPQ;
    }
}

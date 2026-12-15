//! Translation of `tests/PatternBlocks170fTests.inc` against the public Pattern Blocks API.
//! Translated: placing/painting/erasing, played spans, bar snapping with signatures, moving,
//! grabbing, expanding into clips and the undo labels. Skipped: the cases that render or schedule
//! (`RackState`, `scheduleSong`), the export options, the key map, and the pattern-list edits whose
//! Song operations (`insertPattern`, `movePattern`, `clonePattern`) are not part of this API.

use lynx_core::song::history::describe_change;
use lynx_core::song::marker::Marker;
use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::patternblocks::{
    active, any_in_range, as_clips, block_at, drag_target, erase, erase_any_row, erase_range, expand_song, fits,
    grab_offset, length_of, move_block, paint_range, place, played_end, BLOCK_TRACK,
};
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::{schedule_song, ticks_per_sample, EventBuffer, EventType};
use lynx_core::song::{Clip, Song};

const BAR: i64 = 4 * PPQ as i64;

// patterns P1 (1 bar, a note per beat on channel 0), P2 (2 bars), P3 (1 bar, empty)
fn block_song() -> Song {
    let mut s = Song::default();
    s.channels.resize(1, Default::default());
    s.patterns.resize(3, Default::default());
    for i in 0..3 {
        s.patterns[i].name = format!("P{}", i + 1);
    }
    for step in [0, 4, 8, 12] {
        s.patterns[0].toggle_step(0, step, false);
    }
    s.patterns[1].length_ticks = 8 * PPQ as i64;
    s.patterns[1].toggle_step(0, 0, false);
    s.pattern_blocks_on = true;
    s.mode = PlayMode::Song;
    s
}

#[test]
fn pb170f_click_places_whole_pattern_on_the_bar() {
    let mut s = block_song();
    // a click anywhere in bar 3 places P1 at bar 3's start (no pattern to choose: the row is the pattern)
    assert!(place(&mut s, 0, 2 * BAR + 300));
    assert_eq!(s.blocks.len(), 1);
    assert_eq!((s.blocks[0].pattern, s.blocks[0].start), (0, 2 * BAR));
    // the same bar again, or inside the block: nothing (blocks never stack)
    assert!(!place(&mut s, 0, 2 * BAR + 10));
    // a 2-bar pattern: a block on bar 1 covers bars 1-2, so bar 2 is taken, bar 3 is free
    assert!(place(&mut s, 1, 0));
    assert!(!place(&mut s, 1, BAR + 5));
    assert!(!fits(&s, 1, BAR));
    assert!(place(&mut s, 1, 2 * BAR));
    // the length is the pattern's: never stored, never cropped
    assert_eq!(length_of(&s, 1), 2 * BAR);
    let clips = as_clips(&s);
    assert_eq!(clips.len(), 3);
    for c in &clips {
        assert_eq!(c.offset, 0);
        assert_eq!(c.length, length_of(&s, c.pattern));
        assert_eq!(c.track, BLOCK_TRACK);
    }
    // missing patterns can't be painted
    assert!(!place(&mut s, 7, 0) && !place(&mut s, -1, 0));
    // blocks are kept sorted by row, then start
    assert!(s.blocks.windows(2).all(|w| w[0].pattern < w[1].pattern || (w[0].pattern == w[1].pattern && w[0].start <= w[1].start)));
}

#[test]
fn pb170f_drag_paints_at_pattern_length_and_right_drag_erases() {
    let mut s = block_song();
    // dragging a 2-bar row over bars 1-4 paints bars 1 and 3 (each bar where a whole block fits), either direction
    assert_eq!(paint_range(&mut s, 1, 4 * BAR - 1, 0), 2);
    assert_eq!(s.blocks.len(), 2);
    assert_eq!(s.blocks[0].start, 0);
    assert_eq!(s.blocks[1].start, 2 * BAR);
    // a 1-bar row: every bar
    assert_eq!(paint_range(&mut s, 0, 0, 3 * BAR + 20), 4);

    // right-click erases the block under the mouse (anywhere inside it), a right-drag every block crossed
    assert!(block_at(&s, 1, 3 * BAR + 7) >= 0);
    assert!(erase(&mut s, 1, 3 * BAR + 7));
    assert!(!erase(&mut s, 1, 3 * BAR + 7));
    assert_eq!(erase_range(&mut s, 0, BAR + 1, 2 * BAR + 1), 2);
    let left = s.blocks.iter().filter(|b| b.pattern == 0).count();
    assert_eq!(left, 2);
}

#[test]
fn pb170f_blocks_play_in_song_mode_and_set_the_song_length() {
    let mut s = block_song();
    assert!(place(&mut s, 0, BAR)); // P1 on bar 2
    assert!(place(&mut s, 1, 2 * BAR)); // P2 on bars 3-4
    // the song ends at the last block's end (FL: Song mode loops at the end of the last item)
    assert_eq!(s.song_length(), 4 * BAR);

    // what the audio engine plays: the rack's song copy holds them as plain clips
    let mut playing = s.clone();
    expand_song(&mut playing);
    assert!(playing.blocks.is_empty() && !playing.pattern_blocks_on);
    assert_eq!(playing.playlist.size(), 2);
    let tps = ticks_per_sample(120.0, 48000.0); // 1 beat = 24000 samples
    let mut ev = EventBuffer::new();
    schedule_song(&playing, 0.0, 16 * 24000, tps, &mut ev, false, None, false, false, false);
    let ons: Vec<i32> = (0..ev.size())
        .filter(|&i| matches!(ev.get(i).r#type, EventType::On))
        .map(|i| ev.get(i).sample_offset)
        .collect();
    // P1's 4 beats in bar 2 (beats 4-7), P2's single note at bar 3 (beat 8)
    assert_eq!(ons.len(), 5);
    assert_eq!((ons[0], ons[3], ons[4]), (4 * 24000, 7 * 24000, 8 * 24000));

    // the option off: the blocks stay in the project but don't play (and don't lengthen the song)
    s.pattern_blocks_on = false;
    assert!(!active(&s));
    assert_eq!(s.song_length(), BAR); // an empty arrangement: the current pattern's length
}

#[test]
fn pb170f_blocks_and_clips_play_together() {
    let mut s = block_song();
    s.playlist.push(Clip { pattern: 0, start: 0, length: BAR, ..Default::default() }); // P1 as a clip on bar 1
    assert!(place(&mut s, 0, BAR)); // and as a block on bar 2
    let mut copy = s.clone();
    expand_song(&mut copy);
    assert_eq!(copy.playlist.size(), 2);
    assert!(copy.blocks.is_empty());
    expand_song(&mut copy); // twice is harmless
    assert_eq!(copy.playlist.size(), 2);
    let tps = ticks_per_sample(120.0, 48000.0);
    let mut ev = EventBuffer::new();
    schedule_song(&copy, 0.0, 8 * 24000, tps, &mut ev, false, None, false, false, false);
    let ons = (0..ev.size()).filter(|&i| matches!(ev.get(i).r#type, EventType::On)).count();
    assert_eq!(ons, 8);
}

#[test]
fn pb170f_a_grown_pattern_is_cut_at_its_next_block() {
    let mut s = block_song();
    assert_eq!(paint_range(&mut s, 0, 0, BAR + 1), 2); // P1 on bars 1 and 2
    s.patterns[0].length_ticks = 2 * BAR; // P1 grows to 2 bars
    assert_eq!(played_end(&s, &s.blocks, 0), BAR); // the first stops where the second starts
    assert_eq!(played_end(&s, &s.blocks, 1), 3 * BAR);
    let clips = as_clips(&s);
    assert_eq!(clips.len(), 2);
    assert_eq!((clips[0].length, clips[1].length), (BAR, 2 * BAR));
    assert_eq!(block_at(&s, 0, BAR + 3), 1);
    assert_eq!(s.song_length(), 3 * BAR);
}

#[test]
fn pb170f_bars_follow_time_signature_changes() {
    let mut s = block_song();
    // 3/4 from bar 2 (tick 4 beats): bar 2 = [4, 7) beats, bar 3 = [7, 10)
    s.add_marker(Marker { tick: 4 * PPQ as i64, numerator: 3, denominator: 4, ..Default::default() });
    s.patterns[2].length_ticks = 3 * PPQ as i64; // P3: a 3-beat pattern
    assert!(place(&mut s, 2, 8 * PPQ as i64)); // inside bar 3
    assert_eq!(s.blocks.last().unwrap().start, 7 * PPQ as i64);
    assert_eq!(paint_range(&mut s, 2, 4 * PPQ as i64, 6 * PPQ as i64), 1);
    assert_eq!(s.blocks.len(), 2);
    assert_eq!(s.blocks[0].start, 4 * PPQ as i64);
}

#[test]
fn pb170f_move_block_within_its_row() {
    let mut s = block_song();
    assert!(place(&mut s, 0, BAR)); // P1 on bars 2 and 4
    assert!(place(&mut s, 0, 3 * BAR));

    // dragging the bar-2 block to bar 3 moves it there, keeping the row and the order
    assert_eq!(move_block(&mut s, 0, BAR, 2 * BAR), 2 * BAR);
    assert_eq!(s.blocks.len(), 2);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (2 * BAR, 3 * BAR));
    assert_eq!((s.blocks[0].pattern, s.blocks[1].pattern), (0, 0));
    // the same bar: a no-op returning the current start
    assert_eq!(move_block(&mut s, 0, 2 * BAR, 2 * BAR + 10), 2 * BAR);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (2 * BAR, 3 * BAR));
    // the source tick may be anywhere inside the block's played span, not just its start
    assert_eq!(move_block(&mut s, 0, 2 * BAR + 10, 2 * BAR + 500), 2 * BAR);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (2 * BAR, 3 * BAR));
    // onto the occupied bar: it stays where it was
    assert_eq!(move_block(&mut s, 0, 2 * BAR, 3 * BAR), 2 * BAR);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (2 * BAR, 3 * BAR));
    // no block of that row there: -1, and nothing changes
    assert_eq!(move_block(&mut s, 0, 0, BAR), -1);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (2 * BAR, 3 * BAR));
    // not a row at all: -1 as well
    assert_eq!(move_block(&mut s, 7, 2 * BAR, BAR), -1);
    assert_eq!(move_block(&mut s, -1, 2 * BAR, BAR), -1);
    // a negative target clamps to bar 1, which is free here
    assert_eq!(move_block(&mut s, 0, 2 * BAR, -500), 0);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (0, 3 * BAR));
}

#[test]
fn pb170f_move_cut_blocks_and_order() {
    let mut s = block_song();
    assert!(place(&mut s, 0, 0)); // P1 on bars 1 and 2
    assert!(place(&mut s, 0, BAR));
    assert_eq!(move_block(&mut s, 0, 0, 2 * BAR), 2 * BAR);
    assert_eq!(s.blocks.len(), 2);
    assert_eq!((s.blocks[0].start, s.blocks[1].start), (BAR, 2 * BAR));
    assert_eq!(played_end(&s, &s.blocks, 0), 2 * BAR); // the block left behind still plays its whole bar
    assert_eq!(played_end(&s, &s.blocks, 1), 3 * BAR);

    // a grown 2-bar pattern on bars 1 and 3, grown to 3 bars: the first is cut at the second
    let mut grown = block_song();
    assert!(place(&mut grown, 1, 0));
    assert!(place(&mut grown, 1, 2 * BAR));
    grown.patterns[1].length_ticks = 12 * PPQ as i64; // 3 bars
    assert_eq!(played_end(&grown, &grown.blocks, 0), 2 * BAR);
    assert_eq!(move_block(&mut grown, 1, 0, 5 * BAR), 5 * BAR); // to bar 6, past the other block's span
    assert_eq!(grown.blocks.len(), 2);
    assert_eq!((grown.blocks[0].start, grown.blocks[1].start), (2 * BAR, 5 * BAR));
    assert_eq!(played_end(&grown, &grown.blocks, 0), 5 * BAR); // whole again: nothing cuts it now
    assert_eq!(played_end(&grown, &grown.blocks, 1), 8 * BAR);
}

#[test]
fn pb170f_erase_any_row() {
    let mut s = block_song();
    assert!(place(&mut s, 0, BAR)); // P1 on bar 2, P2 on bars 3-4
    assert!(place(&mut s, 1, 2 * BAR));

    // a click-width range on bar 3 meets only P2's span (P1 ends where bar 3 starts)
    assert_eq!(erase_any_row(&mut s, 2 * BAR, 2 * BAR), 1);
    assert_eq!(s.blocks.len(), 1);
    assert_eq!((s.blocks[0].pattern, s.blocks[0].start), (0, BAR));
    // the row-filtered erase removes the same block from the same setup
    let mut row = block_song();
    assert!(place(&mut row, 0, BAR));
    assert!(place(&mut row, 1, 2 * BAR));
    assert_eq!(erase_range(&mut row, 1, 2 * BAR, 2 * BAR), 1);
    assert_eq!(row.blocks.len(), 1);
    assert_eq!(row.blocks[0].pattern, 0);

    // a reversed range erases the same intersecting blocks, on every row (the range is swapped first)
    let mut rev = block_song();
    assert!(place(&mut rev, 0, BAR)); // P1 on [bar, 2*bar), P2 on [2*bar, 4*bar)
    assert!(place(&mut rev, 1, 2 * BAR));
    assert_eq!(erase_any_row(&mut rev, 2 * BAR, BAR), 2);
    assert!(rev.blocks.is_empty());
    // and the row-filtered erase swaps too
    let mut rev_row = block_song();
    assert!(place(&mut rev_row, 0, BAR));
    assert!(place(&mut rev_row, 1, 2 * BAR));
    assert_eq!(erase_range(&mut rev_row, 0, 2 * BAR, BAR), 1);
    assert_eq!(rev_row.blocks.len(), 1);
    assert_eq!(rev_row.blocks[0].pattern, 1);
    // a negative row erases nothing (it is not "any row": that is erase_any_row's job)
    assert_eq!(erase_range(&mut rev_row, -1, 0, 4 * BAR), 0);
    assert_eq!(rev_row.blocks.len(), 1);
    assert_eq!(rev_row.blocks[0].pattern, 1);

    // a range over every row takes them all, whatever the row
    let mut all = block_song();
    assert!(place(&mut all, 0, 0));
    assert!(place(&mut all, 1, BAR));
    assert!(place(&mut all, 2, 2 * BAR));
    assert_eq!(erase_any_row(&mut all, 0, 3 * BAR), 3);
    assert!(all.blocks.is_empty());

    // a range over a gap removes nothing and leaves the list bit-identical
    let mut gap = block_song();
    assert!(place(&mut gap, 0, BAR));
    let kept = gap.blocks.clone();
    assert_eq!(erase_any_row(&mut gap, 5 * BAR, 6 * BAR), 0);
    assert_eq!(gap.blocks, kept);

    // a click inside a block erases it, but exactly at its played end there is nothing to erase
    let mut edge = block_song();
    assert!(place(&mut edge, 0, 0)); // P1 on [0, bar)
    assert_eq!(erase_any_row(&mut edge, BAR, BAR), 0);
    assert_eq!(edge.blocks.len(), 1);
    assert_eq!(erase_any_row(&mut edge, BAR / 2, BAR / 2), 1);
    assert!(edge.blocks.is_empty());
}

#[test]
fn pb170f_move_erase_labels() {
    let mut s = block_song();
    assert!(place(&mut s, 0, BAR));
    assert!(place(&mut s, 0, 3 * BAR));
    let before = s.clone();
    assert_eq!(move_block(&mut s, 0, BAR, 2 * BAR), 2 * BAR);
    assert_eq!(describe_change(&before, &s).text, "Edit pattern blocks"); // same count: an edit, not a paint
    let moved = s.clone();
    assert_eq!(erase_any_row(&mut s, 2 * BAR, 3 * BAR), 2);
    assert_eq!(describe_change(&moved, &s).text, "Erase pattern blocks");
}

#[test]
fn pb170f_erase_takes_only_the_row_under_the_mouse() {
    let mut s = block_song();
    assert!(place(&mut s, 0, 2 * BAR)); // P1 and P3 on bar 3, P2 over bars 3-4
    assert!(place(&mut s, 1, 2 * BAR));
    assert!(place(&mut s, 2, 2 * BAR));

    // a right-click on P1's block: the view erases row 0 only, the other rows keep their blocks on that bar
    assert!(any_in_range(&s, 0, 2 * BAR + 5, 2 * BAR + 5));
    assert_eq!(erase_range(&mut s, 0, 2 * BAR + 5, 2 * BAR + 5), 1);
    assert_eq!(s.blocks.len(), 2);
    assert_eq!((s.blocks[0].pattern, s.blocks[1].pattern), (1, 2));
    // the drag goes down a row: now P2's block goes, P3's stays
    assert!(any_in_range(&s, 1, 2 * BAR + 5, 2 * BAR + 9));
    assert_eq!(erase_range(&mut s, 1, 2 * BAR + 5, 2 * BAR + 9), 1);
    assert_eq!(s.blocks.len(), 1);
    assert_eq!(s.blocks[0].pattern, 2);

    // nothing to erase: an empty row, a span beside the block, either order, no row
    assert!(!any_in_range(&s, 0, 0, 8 * BAR));
    assert!(!any_in_range(&s, 2, 0, 2 * BAR - 1));
    assert!(any_in_range(&s, 2, 3 * BAR - 1, 0));
    assert!(!any_in_range(&s, 2, 3 * BAR, 4 * BAR)); // its played end belongs to the next bar
    assert!(!any_in_range(&s, -1, 0, 8 * BAR));
    assert!(!any_in_range(&s, 9, 0, 8 * BAR));
}

#[test]
fn pb170f_move_keeps_the_grabbed_bar_under_the_mouse() {
    let mut s = block_song();
    assert!(place(&mut s, 1, 2 * BAR)); // the 2-bar P2 over bars 3-4

    // grabbed on its first bar: no offset; on its second bar: one bar; beside it: none
    assert_eq!(grab_offset(&s, 1, 2 * BAR + 10), 0);
    assert_eq!(grab_offset(&s, 1, 3 * BAR + 10), BAR);
    assert_eq!(grab_offset(&s, 1, 4 * BAR), 0);
    assert_eq!(grab_offset(&s, 0, 3 * BAR + 10), 0);

    // pressed on the second bar: a move inside that bar leaves the block where it is (it used to jump a bar)
    let offset = grab_offset(&s, 1, 3 * BAR + 10);
    assert_eq!(drag_target(&s, 3 * BAR + 700, offset), 2 * BAR);
    // one bar to the right, the block follows by one bar; to the left the same; never before bar 1
    assert_eq!(drag_target(&s, 4 * BAR + 1, offset), 3 * BAR);
    let target = drag_target(&s, 4 * BAR + 1, offset);
    assert_eq!(move_block(&mut s, 1, 2 * BAR, target), 3 * BAR);
    assert_eq!(s.blocks.len(), 1);
    assert_eq!(s.blocks[0].start, 3 * BAR);
    assert_eq!(drag_target(&s, 2 * BAR + 1, offset), BAR);
    assert_eq!(drag_target(&s, 5, offset), 0);
    assert_eq!(drag_target(&s, -900, offset), 0);
    // with no offset the target is the bar under the mouse, as for a block placed by the pencil
    assert_eq!(drag_target(&s, 6 * BAR + 3, 0), 6 * BAR);
}

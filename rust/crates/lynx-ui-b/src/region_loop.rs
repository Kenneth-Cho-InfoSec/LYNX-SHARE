//! Port of `src/core/RegionLoop.h` / `RegionLoop.cpp`: the Simple layout's region loop (BandLab's loop handle: drag a
// region right and it repeats end to end). The handle and painting stay the host.

use lynx_core::song::{Clip, ClipKind, Song};

use crate::geom::Rect;

/// Whether a clip can loop: a Playlist pattern or audio clip, longer than 0.
pub fn loopable(song: &Song, clip: i32) -> bool {
    if clip < 0 || clip as usize >= song.playlist.size() {
        return false;
    }
    let c = &song.playlist[clip as usize];
    matches!(c.kind, ClipKind::Pattern | ClipKind::Audio) && c.length > 0 && c.grid_slot < 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// Playlist indices in time order: [0] the region, then its repeats.
    pub clips: Vec<i32>,
    pub start: i64,
    pub end: i64,
    /// One pass (the region's length).
    pub pass: i64,
}

impl Run {
    pub fn empty(&self) -> bool {
        self.clips.is_empty()
    }
    pub fn passes(&self) -> i32 {
        self.clips.len() as i32
    }
}

fn same_content(a: &Clip, b: &Clip) -> bool {
    a.kind == b.kind
        && a.track == b.track
        && a.pattern == b.pattern
        && a.channel == b.channel
        && a.offset == b.offset
        && a.offset_fraction == b.offset_fraction
        && a.gain == b.gain
        && a.pan == b.pan
        && a.pitch == b.pitch
        && a.reversed == b.reversed
        && a.stretch == b.stretch
        && a.muted == b.muted
        && a.groove == b.groove
        && a.follow_key == b.follow_key
        && a.key_shift == b.key_shift
        && a.grid_slot == b.grid_slot
}

fn clip_ending_at(song: &Song, next: &Clip, at: i64, skip: &[i32]) -> i32 {
    (0..song.playlist.size()).find(|&i| {
        let c = &song.playlist[i];
        c.end() == at && c.length >= next.length && same_content(c, next) && !skip.contains(&(i as i32))
    }).map(|i| i as i32).unwrap_or(-1)
}

fn clip_starting_at(song: &Song, region: &Clip, at: i64, skip: &[i32]) -> i32 {
    (0..song.playlist.size()).find(|&i| {
        let c = &song.playlist[i];
        c.start == at && c.length <= region.length && same_content(c, region) && !skip.contains(&(i as i32))
    }).map(|i| i as i32).unwrap_or(-1)
}

/// The run `clip` belongs to (as the region or a repeat). Empty for a clip that can't loop.
pub fn run_of(song: &Song, clip: i32) -> Run {
    let mut run = Run::default();
    if !loopable(song, clip) {
        return run;
    }
    let mut seen = vec![clip];
    let mut first = clip;
    loop {
        let cur = &song.playlist[first as usize];
        let prev = clip_ending_at(song, cur, cur.start, &seen);
        if prev < 0 || (first != clip && song.playlist[prev as usize].length != cur.length) {
            break;
        }
        seen.push(prev);
        first = prev;
    }
    let region = song.playlist[first as usize].clone();
    run.clips = vec![first];
    run.start = region.start;
    run.pass = region.length;
    let mut at = region.end();
    loop {
        let next = clip_starting_at(song, &region, at, &run.clips);
        if next < 0 {
            break;
        }
        run.clips.push(next);
        let n = &song.playlist[next as usize];
        at = n.end();
        if n.length < region.length {
            break;
        }
    }
    run.end = at;
    run
}

/// Where the next clip on the run's track starts after the run's region (i64::MAX: none).
pub fn next_start(song: &Song, run: &Run) -> i64 {
    let mut next = i64::MAX;
    if run.empty() {
        return next;
    }
    let region = &song.playlist[run.clips[0] as usize];
    for i in 0..song.playlist.size() {
        let c = &song.playlist[i];
        if c.track == region.track && c.grid_slot < 0 && c.start > region.start && !run.clips.contains(&(i as i32)) {
            next = next.min(c.start);
        }
    }
    next
}

/// Loops the run of `clip` up to `end` (ticks; at least one whole pass, never past the next clip on the track).
/// Returns the run's new end, or -1 when nothing changed.
pub fn loop_to(song: &mut Song, clip: i32, end: i64) -> i64 {
    let run = run_of(song, clip);
    if run.empty() {
        return -1;
    }
    let region = song.playlist[run.clips[0] as usize].clone();
    let pass = region.length;
    let first_end = region.end();
    let cap = next_start(song, &run);
    let end = first_end.max(end.min(cap));
    if end == run.end {
        return -1;
    }
    let mut repeats: Vec<i32> = run.clips[1..].to_vec();
    repeats.sort_unstable_by(|a, b| b.cmp(a));
    for i in repeats {
        song.playlist.erase(i as usize);
    }
    let mut at = first_end;
    while at < end {
        let mut copy = region.clone();
        copy.start = at;
        copy.length = pass.min(end - at);
        copy.fade_in = 0;
        copy.fade_out = 0;
        copy.crossfade_in = 0;
        copy.crossfade_out = 0;
        copy.fade_curve = 0;
        copy.uid = 0;
        song.playlist.push(copy);
        at += pass;
    }
    end
}

/// BandLab's "Loop until next": fills up to the next clip on the track (or `song_end` when there is none and it is
/// past the run). Returns the new end or -1.
pub fn loop_until_next(song: &mut Song, clip: i32, song_end: i64) -> i64 {
    let run = run_of(song, clip);
    if run.empty() {
        return -1;
    }
    let mut next = next_start(song, &run);
    if next == i64::MAX {
        next = song_end;
    }
    if next <= song.playlist[run.clips[0] as usize].end() {
        return -1;
    }
    loop_to(song, clip, next)
}

/// Removes the repeats: the region stays alone. False when it had none.
pub fn unloop(song: &mut Song, clip: i32) -> bool {
    let run = run_of(song, clip);
    if run.passes() <= 1 {
        return false;
    }
    let mut repeats: Vec<i32> = run.clips[1..].to_vec();
    repeats.sort_unstable_by(|a, b| b.cmp(a));
    for i in repeats {
        song.playlist.erase(i as usize);
    }
    true
}

/// Whether a clip right after `clip` continues its run (C++ `regionLoopContinues`).
pub fn continues(song: &Song, clip: i32) -> bool {
    if clip < 0 || clip as usize >= song.playlist.size() {
        return false;
    }
    let c = &song.playlist[clip as usize];
    (0..song.playlist.size()).any(|i| {
        let o = &song.playlist[i];
        o.track == c.track && o.start == c.end() && o.kind == c.kind && o.pattern == c.pattern && o.channel == c.channel
            && o.offset == c.offset && o.length <= c.length && o.grid_slot < 0 && o.gain == c.gain && o.pitch == c.pitch && o.muted == c.muted
    })
}

/// The loop handle's box (C++ `regionLoopHandle`): a small square at the right end of the clip's name strip.
/// None in the full layout, for a folded track, a clip too small for it, or one its run already continues.
pub fn handle_rect(bounds: Rect, header_height: i32, loopable_clip: bool, continues_run: bool, folded: bool, simple_layout: bool) -> Option<Rect> {
    if !simple_layout || !loopable_clip || folded || bounds.w < 34 || header_height < 9 || continues_run {
        return None;
    }
    let size = 11.min(header_height - 2);
    Some(Rect::new(bounds.x + bounds.w - size - 3, bounds.y + (header_height - size) / 2, size, size))
}

/// The region-loop drag (C++ `regionLoopDragTo`): anchored on the region's track / start / twin so an edit
/// that moved indices cannot lose it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegionDrag {
    pub track: i32,
    pub start: i64,
    pub like: Option<Clip>,
    pub active: bool,
}

impl RegionDrag {
    /// Presses on `clip`'s handle. False when the clip cannot loop.
    pub fn press(&mut self, song: &Song, clip: i32) -> bool {
        let run = run_of(song, clip);
        if run.empty() {
            self.active = false;
            return false;
        }
        let region = &song.playlist[run.clips[0] as usize];
        self.track = region.track;
        self.start = region.start;
        self.like = Some(region.clone());
        self.active = true;
        true
    }

    pub fn region(&self, song: &Song) -> i32 {
        match &self.like {
            Some(like) => region_at(song, self.track, self.start, like),
            None => -1,
        }
    }

    /// Drags to `tick` (already snapped by the caller when snap is on): the end is clamped to the first
    /// pass below and the next clip on the track above. Returns the new end, or -1 for no change.
    pub fn drag_to(&mut self, song: &mut Song, tick: i64) -> i64 {
        if !self.active {
            return -1;
        }
        let region = self.region(song);
        if region < 0 {
            return -1;
        }
        let run = run_of(song, region);
        let first_end = song.playlist[region as usize].end();
        let end = first_end.max(tick.min(next_start(song, &run)));
        if end == run.end {
            return -1;
        }
        loop_to(song, region, end)
    }

    pub fn release(&mut self) {
        self.active = false;
        self.like = None;
    }
}

/// The clip menu's region items (C++ `withRegionLoopItems`): (label, enabled).
pub fn menu_items(song: &Song, clip: i32, simple_layout: bool) -> Vec<(&'static str, bool)> {
    if !simple_layout || !loopable(song, clip) {
        return Vec::new();
    }
    vec![("Loop until next", true), ("Unloop", run_of(song, clip).passes() > 1)]
}

/// The run's region after an edit that may have moved indices, or -1.
pub fn region_at(song: &Song, track: i32, start: i64, like: &Clip) -> i32 {
    (0..song.playlist.size())
        .find(|&i| {
            let c = &song.playlist[i];
            c.track == track && c.start == start && c.kind == like.kind && c.pattern == like.pattern && c.channel == like.channel && c.grid_slot < 0
        })
        .map(|i| i as i32)
        .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::pattern::Pattern;

    // tests/Blx190jrTests.inc
    #[test]
    fn blx190jr_region_loop() {
        let mut song = Song::default();
        song.playlist.clear();
        song.patterns = vec![Pattern::default(), Pattern::default()];
        song.patterns[0].length_ticks = 4 * 960;
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 2, start: 960, length: 4 * 960, fade_in: 10, ..Default::default() };
        let other = Clip { pattern: 1, start: 15 * 960, ..a.clone() };
        song.playlist.push(a.clone());
        song.playlist.push(other.clone());
        assert!(loopable(&song, 0) && run_of(&song, 0).passes() == 1);
        assert_eq!(loop_to(&mut song, 0, a.start + 10 * 960), a.start + 10 * 960);
        let run = run_of(&song, 0);
        assert_eq!((run.passes(), run.pass, run.start, run.end), (3, 4 * 960, 960, 11 * 960));
        assert_eq!(song.playlist.size(), 4);
        assert_eq!((song.playlist[2].fade_in, song.playlist[3].length, song.playlist[3].uid), (0, 2 * 960, 0));
        assert_eq!(run_of(&song, 3).clips[0], 0);
        assert_eq!(run_of(&song, 2).passes(), 3);
        assert_eq!(loop_to(&mut song, 2, 0), a.end());
        assert_eq!(run_of(&song, 0).passes(), 1);
        assert_eq!(loop_to(&mut song, 0, 40 * 960), 15 * 960);
        assert_eq!(run_of(&song, 0).end, 15 * 960);
        assert_eq!(next_start(&song, &run_of(&song, 0)), 15 * 960);
        assert!(unloop(&mut song, 0) && song.playlist.size() == 2);
        assert!(!unloop(&mut song, 0));
        assert_eq!(loop_until_next(&mut song, 0, 0), 15 * 960);
        assert_eq!(run_of(&song, 0).passes(), 4);
        let last = region_at(&song, 2, 15 * 960, &other);
        assert!(last >= 0);
        assert_eq!(loop_until_next(&mut song, last, 23 * 960), 23 * 960);
        assert_eq!(run_of(&song, last).passes(), 2);
        let lone = Clip { track: 3, start: a.end(), ..a.clone() };
        song.playlist.push(lone);
        assert_eq!(run_of(&song, song.playlist.size() as i32 - 1).passes(), 1);
    }

    #[test]
    fn the_handle_and_the_drag_repeat_the_region() {
        let mut song = Song::default();
        song.playlist.clear();
        song.patterns = vec![Pattern::default(), Pattern::default()];
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 2, start: 960, length: 4 * 960, ..Default::default() };
        let other = Clip { pattern: 1, start: 15 * 960, ..a.clone() };
        song.playlist.push(a.clone());
        song.playlist.push(other);

        // the handle: right end of the name strip, gone when the run continues / layout is not Simple
        let bounds = Rect::new(100, 40, 200, 38);
        assert_eq!(handle_rect(bounds, 18, true, false, false, true), Some(Rect::new(286, 43, 11, 11)));
        assert_eq!(handle_rect(bounds, 18, true, true, false, true), None);
        assert_eq!(handle_rect(bounds, 18, true, false, true, true), None);
        assert_eq!(handle_rect(bounds, 18, true, false, false, false), None);
        assert_eq!(handle_rect(Rect::new(100, 40, 30, 38), 18, true, false, false, true), None);
        assert_eq!(handle_rect(bounds, 8, true, false, false, true), None);
        assert!(!continues(&song, 0));
        assert_eq!(menu_items(&song, 0, true), vec![("Loop until next", true), ("Unloop", false)]);
        assert!(menu_items(&song, 0, false).is_empty());

        // the drag repeats to the tick, clamped at the region's end below and the next clip above
        let mut drag = RegionDrag::default();
        assert!(drag.press(&song, 0));
        assert_eq!(drag.drag_to(&mut song, 0), -1); // already one pass: nothing changes
        assert_eq!(drag.drag_to(&mut song, 11 * 960), 11 * 960);
        assert_eq!(run_of(&song, 0).passes(), 3);
        assert!(continues(&song, 0));
        assert_eq!(menu_items(&song, drag.region(&song), true)[1], ("Unloop", true));
        assert_eq!(drag.drag_to(&mut song, 99 * 960), 15 * 960); // capped at the other clip
        drag.release();
        assert_eq!(drag.drag_to(&mut song, 960), -1);
        assert!(!RegionDrag::default().press(&song, -1));
        // pressing a repeat anchors on the region, not the repeat
        let mut drag = RegionDrag::default();
        assert!(drag.press(&song, 2));
        assert_eq!((drag.track, drag.start), (2, 960));
    }

    // loopable's guards and runOf's back / forward pass rules (RegionLoop.cpp).
    #[test]
    fn run_of_edges() {
        let mut song = Song::default();
        song.playlist.clear();
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 1, start: 100, length: 100, ..Default::default() };

        // guards: out of range, grid clips, empty and non-loopable kinds
        assert!(!loopable(&song, -1) && !loopable(&song, 0));
        song.playlist.push(a.clone());
        assert!(loopable(&song, 0));
        song.playlist.push(Clip { grid_slot: 2, ..a.clone() });
        assert!(!loopable(&song, 1));
        song.playlist.push(Clip { length: 0, ..a.clone() });
        assert!(!loopable(&song, 2));
        song.playlist.push(Clip { kind: ClipKind::Automation, ..a.clone() });
        assert!(!loopable(&song, 3));

        // region, a shorter last repeat, then a clip that must not join it
        song.playlist.clear();
        song.playlist.push(a.clone());
        song.playlist.push(Clip { start: 200, length: 80, ..a.clone() });
        song.playlist.push(Clip { start: 280, ..a.clone() });
        let run = run_of(&song, 0);
        assert_eq!((run.clips.clone(), run.start, run.pass, run.end), (vec![0, 1], 100, 100, 280));
        assert_eq!(run_of(&song, 1).clips, vec![0, 1]); // a repeat finds its region
        assert_eq!(run_of(&song, 2).clips, vec![2]); // the shorter pass ends the run
        assert_eq!(run.passes(), 2);

        // different content (pattern) is not a repeat, backwards or forwards
        song.playlist.push(Clip { start: 400, pattern: 1, ..a.clone() });
        song.playlist.push(Clip { start: 500, ..a.clone() });
        assert_eq!(run_of(&song, 3).clips, vec![3]);
        assert_eq!(run_of(&song, 4).clips, vec![4]);
    }

    // nextStart's exclusions and loopTo / loopUntilNext / unloop clamping.
    #[test]
    fn loop_edits_edges() {
        let mut song = Song::default();
        song.playlist.clear();
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 1, start: 0, length: 100, ..Default::default() };
        song.playlist.push(a.clone());
        song.playlist.push(Clip { start: -50, ..a.clone() }); // before the region: ignored
        song.playlist.push(Clip { start: 120, track: 2, ..a.clone() }); // another track
        song.playlist.push(Clip { start: 130, grid_slot: 1, ..a.clone() }); // a grid clip
        song.playlist.push(Clip { start: 350, pattern: 1, ..a.clone() }); // the next real clip

        assert_eq!(next_start(&song, &Run::default()), i64::MAX);
        let run = run_of(&song, 0);
        assert_eq!(next_start(&song, &run), 350);

        // already one pass: a shorter ask changes nothing
        assert_eq!(loop_to(&mut song, 0, 50), -1);
        assert_eq!(run_of(&song, 0).passes(), 1);
        // a partial last pass, then the cap at the next clip
        assert_eq!(loop_to(&mut song, 0, 250), 250);
        assert_eq!(run_of(&song, 0).passes(), 3);
        assert_eq!(song.playlist[run_of(&song, 0).clips[2] as usize].length, 50);
        assert_eq!(loop_to(&mut song, 0, 1000), 350);
        assert_eq!(run_of(&song, 0).end, 350);
        // back down to one pass, then nothing left to unloop
        assert_eq!(loop_to(&mut song, 0, 0), 100);
        assert_eq!(run_of(&song, 0).passes(), 1);
        assert!(!unloop(&mut song, 0));
        // Loop until next: the next clip, or the song end when there is none
        assert_eq!(loop_until_next(&mut song, 0, 0), 350);
        song.playlist.erase(4);
        assert_eq!(loop_until_next(&mut song, 0, 50), -1); // song end not past the region
        assert_eq!(loop_until_next(&mut song, 0, 500), 500);
        assert!(unloop(&mut song, 0));
    }

    // continues, the handle's box bounds, the menu items and regionAt's match fields.
    #[test]
    fn continues_handle_and_region_edges() {
        let mut song = Song::default();
        song.playlist.clear();
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 1, start: 100, length: 100, ..Default::default() };
        song.playlist.push(a.clone());
        assert!(!continues(&song, -1) && !continues(&song, 0)); // no clip after it yet
        song.playlist.push(Clip { start: 200, length: 50, ..a.clone() });
        assert!(continues(&song, 0));
        // any of the compared fields breaking the chain
        for broken in [
            Clip { track: 2, ..song.playlist[1].clone() },
            Clip { kind: ClipKind::Audio, ..song.playlist[1].clone() },
            Clip { pattern: 2, ..song.playlist[1].clone() },
            Clip { channel: 3, ..song.playlist[1].clone() },
            Clip { offset: 4, ..song.playlist[1].clone() },
            Clip { gain: 0.5, ..song.playlist[1].clone() },
            Clip { pitch: 2.0, ..song.playlist[1].clone() },
            Clip { muted: true, ..song.playlist[1].clone() },
            Clip { length: 101, ..song.playlist[1].clone() },
            Clip { grid_slot: 1, ..song.playlist[1].clone() },
        ] {
            song.playlist[1] = broken;
            assert!(!continues(&song, 0));
        }

        // the handle: 11 px (or the header's height minus 2), 3 px from the right edge, centred
        let b = Rect::new(100, 40, 34, 38);
        assert_eq!(handle_rect(b, 9, true, false, false, true), Some(Rect::new(124, 41, 7, 7)));
        assert_eq!(handle_rect(Rect::new(100, 40, 33, 38), 9, true, false, false, true), None);
        assert_eq!(handle_rect(b, 8, true, false, false, true), None);
        assert_eq!(handle_rect(b, 100, true, false, false, true), Some(Rect::new(120, 84, 11, 11)));
        for (loopable_clip, continues_run, folded, simple) in [(false, false, false, true), (true, true, false, true), (true, false, true, true), (true, false, false, false)] {
            assert_eq!(handle_rect(b, 38, loopable_clip, continues_run, folded, simple), None);
        }

        // regionAt ignores the offset but needs the track, start, source and a Playlist clip
        let like = song.playlist[0].clone();
        assert_eq!(region_at(&song, 1, 100, &like), 0);
        assert_eq!(region_at(&song, 1, 100, &Clip { offset: 9, ..like.clone() }), 0);
        assert_eq!(region_at(&song, 1, 100, &Clip { pattern: 7, ..like.clone() }), -1);
        assert_eq!(region_at(&song, 2, 100, &like), -1);
        song.playlist[0].grid_slot = 1;
        assert_eq!(region_at(&song, 1, 100, &like), -1);
        song.playlist[0].grid_slot = -1;

        // the menu: only in Simple, only for a loopable clip; Unloop only with repeats
        assert_eq!(menu_items(&song, 0, true), vec![("Loop until next", true), ("Unloop", false)]);
        assert!(menu_items(&song, 0, false).is_empty());
        assert!(menu_items(&song, -1, true).is_empty());
        loop_to(&mut song, 0, 250);
        assert_eq!(menu_items(&song, 0, true)[1], ("Unloop", true));
    }
}

//! The Simple layout's region loop (round 190jr, BUILD-LIST 13; BandLab's loop handle: the circular arrow at a
//! region's top right corner, dragged right to repeat the region, PROVEN in bandlab190p shots 05 / 18). A loop is a
//! run of repeats: the region, then copies of it end to end on its track (same pattern or audio, same offset and
//! length; the last may be shorter where the loop was let go). Copies, not a new clip field, so every engine, export
//! and layout plays a loop as it is drawn, whatever Options › "Stretched pattern clips loop their pattern" says.
//! Pattern repeats share the pattern (an edit of the notes plays in every pass, as in BandLab). Plain edits for
//! AudioEngine::editSong. No JUCE.
//!
//! Port of `core/RegionLoop.{h,cpp}`."""

use crate::song::clip::{Clip, ClipKind};
use crate::song::song::Song;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub clips: Vec<i32>, // Playlist indices, in time order: [0] the region, then its repeats
    pub start: i64,
    pub end: i64,
    pub pass: i64, // one pass (the region's length)
}

impl Run {
    pub fn empty(&self) -> bool {
        self.clips.is_empty()
    }
    pub fn passes(&self) -> i32 {
        self.clips.len() as i32
    }
}

/// A repeat plays what the region plays: the same source from the same place, with the same clip settings.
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
    for i in 0..song.playlist.len() as i32 {
        let c = &song.playlist[i as usize];
        if c.end() == at && c.length >= next.length && same_content(c, next) && !skip.contains(&i) {
            return i;
        }
    }
    -1
}

fn clip_starting_at(song: &Song, region: &Clip, at: i64, skip: &[i32]) -> i32 {
    for i in 0..song.playlist.len() as i32 {
        let c = &song.playlist[i as usize];
        if c.start == at && c.length <= region.length && same_content(c, region) && !skip.contains(&i) {
            return i;
        }
    }
    -1
}

/// Whether a clip can loop: a pattern or audio clip of the Playlist (not the clip grid's), longer than 0.
pub fn loopable(song: &Song, clip: i32) -> bool {
    if clip < 0 || clip >= song.playlist.len() as i32 {
        return false;
    }
    let c = &song.playlist[clip as usize];
    (c.kind == ClipKind::Pattern || c.kind == ClipKind::Audio) && c.length > 0 && c.grid_slot < 0
}

/// The run `clip` belongs to (as the region or a repeat). Empty for a clip that can't loop.
pub fn run_of(song: &Song, clip: i32) -> Run {
    let mut run = Run::default();
    if !loopable(song, clip) {
        return run;
    }
    // back to the region: each earlier pass is a whole pass (as long as the clip after it, or longer for the last)
    let mut seen = vec![clip];
    let mut first = clip;
    loop {
        let cur = song.playlist[first as usize].clone();
        let prev = clip_ending_at(song, &cur, cur.start, &seen);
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
    // forward: whole passes, the last one may be shorter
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

/// Where the next clip on the run's track starts after the run's region (`i64::MAX`: none), ignoring the run's own
/// clips.
pub fn next_start(song: &Song, run: &Run) -> i64 {
    let mut next = i64::MAX;
    if run.empty() {
        return next;
    }
    let region = &song.playlist[run.clips[0] as usize];
    for i in 0..song.playlist.len() as i32 {
        let c = &song.playlist[i as usize];
        if c.track == region.track
            && c.grid_slot < 0
            && c.start > region.start
            && !run.clips.contains(&i)
        {
            next = next.min(c.start);
        }
    }
    next
}

/// Loops the run of `clip` up to `end` (ticks; at least one whole pass, never past the next clip on the track): the
/// repeats are rebuilt as whole passes, the last one shorter when `end` cuts it. Returns the run's new end, or −1
/// when nothing changed. Indices of other clips may move (repeats are erased and appended).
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
    // the old repeats out (highest index first), the new ones appended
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
        copy.fade_in = 0; // (the region's fades stay on the region)
        copy.fade_out = 0;
        copy.crossfade_in = 0;
        copy.crossfade_out = 0;
        copy.fade_curve = 0;
        copy.uid = 0; // (a new clip: uids::normalize gives it its own)
        song.playlist.push(copy);
        at += pass;
    }
    end
}

/// BandLab's "Loop until next": the run fills up to the next clip on its track (or `song_end` when there is none and
/// `song_end` is past the run). Returns the new end or −1.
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

/// The index of the run's region after an edit that may have moved indices (the clip at `start` on `track` of that
/// kind and source), or −1.
pub fn region_at(song: &Song, track: i32, start: i64, like: &Clip) -> i32 {
    for i in 0..song.playlist.len() as i32 {
        let c = &song.playlist[i as usize];
        if c.track == track
            && c.start == start
            && c.kind == like.kind
            && c.pattern == like.pattern
            && c.channel == like.channel
            && c.grid_slot < 0
        {
            return i;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::meter::PPQ;

    // blx190jr_region_loop (Blx190jrTests.inc)
    #[test]
    fn region_loop() {
        let mut song = Song::default();
        song.playlist.clear();
        let mut a = Clip {
            kind: ClipKind::Pattern,
            pattern: 0,
            track: 2,
            start: PPQ,
            length: 4 * PPQ,
            fade_in: 10,
            ..Clip::default()
        };
        let mut other = a.clone();
        other.pattern = 1;
        other.start = 15 * PPQ;
        song.playlist.push(a.clone());
        song.playlist.push(other.clone());
        a.fade_in = 10;
        assert!(loopable(&song, 0) && run_of(&song, 0).passes() == 1);
        // drag to 2.5 passes: whole passes, then a half
        assert_eq!(loop_to(&mut song, 0, a.start + 10 * PPQ), a.start + 10 * PPQ);
        let run = run_of(&song, 0);
        assert_eq!(run.passes(), 3);
        assert_eq!((run.pass, run.start, run.end), (4 * PPQ, PPQ, 11 * PPQ));
        assert_eq!(song.playlist.len(), 4);
        assert_eq!(song.playlist[2].fade_in, 0);
        assert_eq!(song.playlist[3].length, 2 * PPQ);
        assert_eq!(song.playlist[3].uid, 0);
        // any repeat finds the same run; shorter than one pass is not possible
        assert_eq!(run_of(&song, 3).clips[0], 0);
        assert_eq!(run_of(&song, 2).passes(), 3);
        assert_eq!(loop_to(&mut song, 2, 0), a.end());
        assert_eq!(run_of(&song, 0).passes(), 1);
        // never past the next clip: Loop until next stops at it
        assert_eq!(loop_to(&mut song, 0, 40 * PPQ), 15 * PPQ);
        assert_eq!(run_of(&song, 0).end, 15 * PPQ);
        assert_eq!(next_start(&song, &run_of(&song, 0)), 15 * PPQ);
        assert!(unloop(&mut song, 0) && song.playlist.len() == 2 && !unloop(&mut song, 0));
        assert_eq!(loop_until_next(&mut song, 0, 0), 15 * PPQ);
        assert_eq!(run_of(&song, 0).passes(), 4);
        // the last clip of a track: until the song's end
        let last = region_at(&song, 2, 15 * PPQ, &other);
        assert!(last >= 0);
        assert_eq!(loop_until_next(&mut song, last, 23 * PPQ), 23 * PPQ);
        assert_eq!(run_of(&song, last).passes(), 2);
        // a clip of another track or another source is not a repeat; a different gain breaks the run
        let mut lone = a.clone();
        lone.track = 3;
        lone.start = a.end();
        song.playlist.push(lone);
        assert_eq!(run_of(&song, (song.playlist.len() - 1) as i32).passes(), 1);
        let mut louder = song.playlist[run_of(&song, 0).clips[1] as usize].clone();
        assert!(unloop(&mut song, 0));
        louder.start = a.end();
        louder.gain = 0.5;
        song.playlist.push(louder);
        assert_eq!(run_of(&song, 0).passes(), 1);
        // audio clips loop too; automation clips and grid slots don't
        let audio = Clip {
            kind: ClipKind::Audio,
            channel: 0,
            track: 5,
            length: PPQ,
            ..Clip::default()
        };
        song.playlist.push(audio);
        let last_idx = (song.playlist.len() - 1) as i32;
        assert_eq!(loop_to(&mut song, last_idx, 3 * PPQ), 3 * PPQ);
        let automation = Clip {
            kind: ClipKind::Automation,
            length: PPQ,
            ..Clip::default()
        };
        song.playlist.push(automation);
        let last_idx = (song.playlist.len() - 1) as i32;
        assert!(!loopable(&song, last_idx) && loop_to(&mut song, last_idx, 9 * PPQ) == -1);
    }

    #[test]
    fn empty_and_out_of_range_runs() {
        let song = Song::default();
        assert!(!loopable(&song, 0));
        assert!(run_of(&song, -1).empty());
        assert_eq!(next_start(&song, &Run::default()), i64::MAX);
        let empty = Run::default();
        assert_eq!(empty.passes(), 0);
    }
}

//! Capture automation (round 190op, LYNX extra): knob, fader and button moves made while the
//! transport plays but nothing records are kept in a buffer of the last minutes; "Capture
//! automation" turns the last continuous gesture of each moved control into automation, in the
//! layout's own automation form (AudioEngine::captureAutomation, engine-side, not ported here),
//! one undo step. Port of `src/core/CaptureAutomation.h` (buffer, play passes, last gestures).
//!
//! The buffer lives on the message thread only; the audio thread never sees it.

use std::collections::VecDeque;

use crate::song::automation::AutomationTarget;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub target: AutomationTarget,
    pub ms: f64,    // when (millisecond counter)
    pub tick: f64,  // the transport position then (unwrapped, before loops are folded)
    pub value: f32, // 0..1
    pub song_mode: bool, // the transport played the song (else a pattern)
    // The Clip-launch layout: the grid clip playing on the control's track then, -1: none.
    pub clip_pattern: i32,
    pub clip_tick: f64,
    pub clip_end: i64,
    pub pass: i32, // the play pass it was made in (Buffer::note_playing), 0: unknown
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            target: AutomationTarget::default(),
            ms: 0.0,
            tick: 0.0,
            value: 0.0,
            song_mode: true,
            clip_pattern: -1,
            clip_tick: 0.0,
            clip_end: 0,
            pass: 0,
        }
    }
}

// Round 190pa: one stretch of playing without recording (from a start to a stop), in transport
// positions as Entry::tick; Latch holds a gesture's last value to the pass's end, Write also from
// its start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub id: i32,
    pub start_tick: f64,
    pub end_tick: f64,
}

pub const DEFAULT_WINDOW_MS: f64 = 2.0 * 60.0 * 1000.0; // the last two minutes
pub const MERGE_MS: f64 = 10.0; // at most one point per control per 10 ms
pub const MAX_ENTRIES: usize = 200_000; // (a hard bound: about 30 controls moved for two minutes)
const MAX_PASSES: usize = 256;

#[derive(Clone, Debug)]
pub struct Buffer {
    pub window_ms: f64,
    list: VecDeque<Entry>,
    passes: VecDeque<Pass>,
    pass_counter: i32,
    playing: bool,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Buffer {
    pub fn new() -> Self {
        Self { window_ms: DEFAULT_WINDOW_MS, list: VecDeque::new(), passes: VecDeque::new(), pass_counter: 0, playing: false }
    }

    // A sample of a moved control; a sample of the same control less than 10 ms after its last
    // one replaces it. Only the last 64 entries are searched, back to front.
    pub fn add(&mut self, e: Entry) {
        let now = e.ms;
        let n = self.list.len().min(64);
        for idx in (self.list.len() - n..self.list.len()).rev() {
            if self.list[idx].target == e.target {
                let last = &self.list[idx];
                if e.ms - last.ms < MERGE_MS && e.song_mode == last.song_mode && e.clip_pattern == last.clip_pattern && e.tick >= last.tick {
                    self.list[idx] = e;
                    self.trim(now);
                    return;
                }
                break;
            }
        }
        self.list.push_back(e);
        self.trim(now);
    }

    // Drops what is older than the window (and anything past the hard bound).
    pub fn trim(&mut self, now_ms: f64) {
        while !self.list.is_empty() && (now_ms - self.list.front().unwrap().ms > self.window_ms || self.list.len() > MAX_ENTRIES) {
            self.list.pop_front();
        }
    }

    // The transport plays (not recording) at `tick` this frame / has stopped. A play after a
    // stop, or a jump back, starts a new pass. current_pass(): the id new entries get (0 stopped).
    pub fn note_playing(&mut self, tick: f64) {
        if !self.playing || self.passes.is_empty() || tick < self.passes.back().unwrap().end_tick {
            self.pass_counter += 1;
            self.passes.push_back(Pass { id: self.pass_counter, start_tick: tick, end_tick: tick });
            if self.passes.len() > MAX_PASSES {
                self.passes.pop_front();
            }
            self.playing = true;
            return;
        }
        self.passes.back_mut().unwrap().end_tick = tick;
    }

    pub fn note_stopped(&mut self) {
        self.playing = false;
    }

    pub fn current_pass(&self) -> i32 {
        if self.playing {
            self.passes.back().map(|p| p.id).unwrap_or(0)
        } else {
            0
        }
    }

    pub fn pass(&self, id: i32) -> Option<&Pass> {
        self.passes.iter().find(|p| p.id == id)
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn size(&self) -> usize {
        self.list.len()
    }

    pub fn entries(&self) -> &VecDeque<Entry> {
        &self.list
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    pub target: AutomationTarget,
    pub points: Vec<Entry>, // oldest first
}

// Whether `b` continues the gesture `a` belongs to: the same transport mode and clip, and at most
// `gap_ticks` later in the transport position (a jump back, a new play or a pause longer than
// that starts a new gesture).
pub fn continues(a: &Entry, b: &Entry, gap_ticks: i64) -> bool {
    a.song_mode == b.song_mode && a.clip_pattern == b.clip_pattern && b.tick >= a.tick && b.tick - a.tick <= gap_ticks as f64
}

// The last continuous gesture of every control moved after `after_ms` (newer than the last
// capture), in the order the controls were first moved. `gap_ticks`: the longest pause inside
// one gesture (two bars).
pub fn last_gestures(entries: &VecDeque<Entry>, after_ms: f64, gap_ticks: i64) -> Vec<Gesture> {
    let mut out: Vec<Gesture> = Vec::new();
    for e in entries {
        if e.ms <= after_ms {
            continue;
        }
        match out.iter_mut().find(|g| g.target == e.target) {
            None => out.push(Gesture { target: e.target, points: vec![e.clone()] }),
            Some(g) => {
                if !continues(g.points.last().unwrap(), e, gap_ticks) {
                    g.points.clear(); // a new gesture: only the last one is captured
                }
                g.points.push(e.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::AutomationTargetKind;
    use crate::song::meter::PPQ;

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, slot: 0, param: 0 }
    }

    fn entry(t: AutomationTarget, ms: f64, tick: f64, value: f32) -> Entry {
        Entry { target: t, ms, tick, value, ..Default::default() }
    }

    // trackstates190op_capture_buffer (the commitAutomationPoints tail needs Recorder, engine-side)
    #[test]
    fn capture_buffer_merges_and_trims() {
        let vol = target(AutomationTargetKind::MixerVolume, 1);
        let pan = target(AutomationTargetKind::MixerPan, 2);
        let mut b = Buffer::default();
        b.add(entry(vol, 100.0, 0.0, 0.1));
        b.add(entry(vol, 105.0, 10.0, 0.2)); // < 10 ms: replaces the last one
        assert_eq!(b.size(), 1);
        assert_eq!((b.entries().back().unwrap().value, b.entries().back().unwrap().tick), (0.2, 10.0));
        b.add(entry(pan, 106.0, 10.0, 0.5));
        b.add(entry(vol, 107.0, 12.0, 0.3)); // (the last vol is 7 ms back, behind a pan sample: still merged)
        assert_eq!(b.size(), 2);
        assert_eq!(b.entries().front().unwrap().value, 0.3);
        b.add(entry(vol, 120.0, 20.0, 0.4));
        assert_eq!(b.size(), 3);
        // The window: two minutes.
        b.add(entry(pan, 100.0 + DEFAULT_WINDOW_MS + 110.0, 30.0, 0.6));
        assert_eq!(b.size(), 1);
        assert_eq!(b.entries().front().unwrap().target, pan);
        b.clear();
        assert!(b.empty());

        // A different clip (or mode) inside 10 ms is a new sample, not a merge.
        let mut on_clip = entry(vol, 200.0, 40.0, 0.7);
        on_clip.clip_pattern = 3;
        b.add(entry(vol, 195.0, 35.0, 0.6));
        b.add(on_clip);
        assert_eq!(b.size(), 2);
    }

    // trackstates190op_capture_buffer: three gestures on two controls -> the last gesture of each
    #[test]
    fn last_gestures_are_the_last_continuous_ones() {
        let vol = target(AutomationTargetKind::MixerVolume, 1);
        let pan = target(AutomationTargetKind::MixerPan, 2);
        let bar = 4.0 * PPQ as f64;
        let mut b = Buffer::default();
        b.add(entry(vol, 1000.0, 0.0, 0.2)); // gesture 1 (vol)
        b.add(entry(vol, 1050.0, 0.5 * bar, 0.3));
        b.add(entry(pan, 1100.0, 0.5 * bar, 0.1)); // gesture 2 (pan)
        b.add(entry(pan, 1200.0, 1.0 * bar, 0.4));
        b.add(entry(vol, 3000.0, 3.0 * bar, 0.6)); // gesture 3 (vol, 2.5 bars after its last point)
        b.add(entry(vol, 3100.0, 3.25 * bar, 0.8));
        let g = last_gestures(b.entries(), -1.0, 2 * PPQ * 4);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].target, vol);
        assert_eq!(g[0].points.len(), 2);
        assert_eq!((g[0].points[0].tick, g[0].points[1].tick), (3.0 * bar, 3.25 * bar));
        assert_eq!(g[1].target, pan);
        assert_eq!(g[1].points.len(), 2);
        assert_eq!(g[1].points[0].tick, 0.5 * bar);
        // Only what is newer than the last capture.
        assert!(last_gestures(b.entries(), 3100.0, 2 * PPQ * 4).is_empty());
        let g = last_gestures(b.entries(), 1150.0, 2 * PPQ * 4);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].target, g[0].points.len()), (pan, 1));
        // A jump back (a new play from the start) ends a gesture.
        b.add(entry(vol, 4000.0, 0.25 * bar, 0.5));
        let g = last_gestures(b.entries(), -1.0, 2 * PPQ * 4);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].points.len(), 1);
        assert_eq!(g[0].points[0].tick, 0.25 * bar);
        // A clip change breaks continuity too.
        let mut clipped = entry(vol, 4100.0, 0.3 * bar, 0.9);
        clipped.clip_pattern = 2;
        assert!(!continues(&entry(vol, 4000.0, 0.25 * bar, 0.5), &clipped, 2 * PPQ * 4));
    }

    // automodes190pa_capture_passes
    #[test]
    fn capture_passes() {
        let mut b = Buffer::default();
        assert_eq!((b.current_pass(), b.pass(1)), (0, None));
        b.note_playing(100.0);
        assert_eq!(b.current_pass(), 1);
        b.note_playing(500.0);
        b.note_playing(900.0);
        let p1 = b.pass(1).unwrap();
        assert_eq!((p1.start_tick, p1.end_tick), (100.0, 900.0));
        b.note_stopped();
        assert_eq!(b.current_pass(), 0);
        assert_eq!(b.pass(1).unwrap().end_tick, 900.0);
        b.note_playing(50.0); // a new play
        assert_eq!(b.current_pass(), 2);
        assert_eq!(b.pass(2).unwrap().start_tick, 50.0);
        b.note_playing(40.0); // a jump back: a new pass
        assert_eq!(b.current_pass(), 3);
        for i in 0..300 {
            b.note_stopped();
            b.note_playing(i as f64);
        }
        assert!(b.pass(1).is_none() && b.pass(b.current_pass()).is_some()); // (the oldest passes are dropped)
    }
}

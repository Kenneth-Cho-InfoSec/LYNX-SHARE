//! Score logger and dump-to-pattern. Port of `core/ScoreLog.{h,cpp}` (REA round 165f):
//! every note played on a MIDI input or the typing keyboard is remembered, recording or not,
//! so "Dump score log to selected pattern" can turn a jam into a pattern. Times are wall-clock
//! milliseconds; the dump converts them to ticks at the project tempo, as FL does.

use crate::song::meter::{Meter, PPQ, TICKS_PER_STEP};
use crate::song::note::Note;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub start_ms: f64,
    pub end_ms: f64, // < 0 while the key is still held
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    // round 170d (Capture MIDI): transport position when played (-1: stopped), and whether it
    // went into a recorded take.
    pub start_tick: f64,
    pub recorded: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            start_ms: 0.0,
            end_ms: -1.0,
            channel: 0,
            key: 60,
            velocity: 0.78,
            start_tick: -1.0,
            recorded: false,
        }
    }
}

/// A fixed-capacity ring of played notes (no allocation after construction). Not thread-safe:
/// the owner locks.
pub struct Log {
    ring: Vec<Entry>,
    head: usize,
    count: usize,
}

impl Log {
    pub fn new(capacity: usize) -> Self {
        Self {
            ring: vec![Entry::default(); capacity.max(1)],
            head: 0,
            count: 0,
        }
    }

    pub fn note_on(
        &mut self,
        ms: f64,
        channel: i32,
        key: i32,
        velocity: f32,
        tick: f64,
        recorded: bool,
    ) {
        let cap = self.ring.len();
        self.ring[self.head] = Entry {
            start_ms: ms,
            end_ms: -1.0,
            channel,
            key,
            velocity,
            start_tick: tick,
            recorded,
        };
        self.head = (self.head + 1) % cap;
        self.count = (self.count + 1).min(cap);
    }

    /// Closes the most recent open note of (channel, key); a release without a note-on is ignored.
    pub fn note_off(&mut self, ms: f64, channel: i32, key: i32) {
        let limit = self.count.min(4096);
        let cap = self.ring.len();
        for i in 1..=limit {
            let idx = (self.head + cap - i) % cap;
            let e = &mut self.ring[idx];
            if e.end_ms < 0.0 && e.channel == channel && e.key == key {
                e.end_ms = ms.max(e.start_ms);
                return;
            }
        }
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.count = 0;
    }

    pub fn size(&self) -> usize {
        self.count
    }

    pub fn capacity(&self) -> usize {
        self.ring.len()
    }

    /// Oldest first.
    pub fn snapshot(&self) -> Vec<Entry> {
        let mut out = Vec::with_capacity(self.count);
        let cap = self.ring.len();
        for i in 0..self.count {
            let idx = (self.head + cap - self.count + i) % cap;
            out.push(self.ring[idx].clone());
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct DumpOptions {
    pub minutes: f64,      // last 2, 5, 10, 20 or 30 minutes
    pub bpm: f64,          // milliseconds become ticks at this tempo
    pub beats_per_bar: i32,
    pub beat_unit: i32,    // (round 190fg: bars of the song's meter)
    pub min_length: i64,   // FL's shortest note: a sixth of a step
}

impl Default for DumpOptions {
    fn default() -> Self {
        Self {
            minutes: 5.0,
            bpm: 130.0,
            beats_per_bar: 4,
            beat_unit: 4,
            min_length: TICKS_PER_STEP / 6,
        }
    }
}

/// The notes of the log as pattern notes, FL's way [DECOMP FLEngine FUN_0124c060]: notes still
/// held are left out; start and end are converted to ticks (rounded); the window reaches back
/// from the end of the last note; the first note starts the pattern (tick 0) and every silence
/// longer than two bars is shortened to two bars.
pub fn dump(log: &[Entry], options: &DumpOptions) -> Vec<Note> {
    let ticks_per_ms = options.bpm.max(1.0) * PPQ as f64 / 60000.0;
    let to_ticks = |ms: f64| -> i64 { (ms * ticks_per_ms).round() as i64 };

    let mut notes: Vec<Note> = Vec::new();
    let mut last_end: i64 = 0;
    for e in log {
        if e.end_ms < 0.0 {
            // still held: FL leaves it out
            continue;
        }
        let mut n = Note::default();
        n.start = to_ticks(e.start_ms);
        n.length = (to_ticks(e.end_ms) - n.start).max(options.min_length);
        n.channel = e.channel;
        n.key = e.key.clamp(0, 127);
        n.velocity = e.velocity.clamp(0.0, 1.0);
        last_end = if notes.is_empty() {
            n.start + n.length
        } else {
            last_end.max(n.start + n.length)
        };
        notes.push(n);
    }

    // the window reaches back from the end of the last note
    let window = to_ticks(options.minutes.max(0.0) * 60000.0);
    notes.retain(|n| n.start >= last_end - window);
    notes.sort_by(|a, b| a.start.cmp(&b.start));

    // the first note at the pattern start, silences longer than two bars shortened to two bars
    let max_gap = 2 * Meter::new(options.beats_per_bar, options.beat_unit).bar();
    let mut shift: i64 = 0;
    let mut covered_until: i64 = 0;
    for (i, n) in notes.iter_mut().enumerate() {
        let start = n.start;
        let end = n.start + n.length; // before shifting
        if i == 0 {
            shift = -start;
        } else if start > covered_until + max_gap {
            shift += covered_until + max_gap - start;
        }
        covered_until = if i == 0 { end } else { covered_until.max(end) };
        n.start += shift;
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_log_ring_pairs_note_offs_and_drops_held_notes() {
        let mut log = Log::new(4);
        log.note_on(0.0, 1, 60, 0.5, -1.0, false);
        log.note_on(100.0, 1, 64, 0.6, -1.0, false);
        log.note_off(200.0, 1, 60);
        log.note_off(300.0, 2, 64); // other channel: ignored
        let snap = log.snapshot();
        assert!(snap.len() == 2 && snap[0].end_ms == 200.0 && snap[1].end_ms < 0.0);
        for i in 0..5 {
            log.note_on(1000.0 + i as f64, 0, 40 + i, 1.0, -1.0, false);
        }
        let snap = log.snapshot();
        assert!(
            log.size() == 4
                && snap.first().unwrap().key == 41
                && snap.last().unwrap().key == 44
        ); // the oldest are overwritten
        log.clear();
        assert!(log.size() == 0 && log.snapshot().is_empty());
    }

    #[test]
    fn score_log_dump_follows_fl() {
        // at 120 BPM a beat is 500 ms = 960 ticks
        let log = vec![
            Entry { start_ms: 10000.0, end_ms: 10250.0, channel: 0, key: 60, velocity: 0.8, start_tick: -1.0, recorded: false },
            Entry { start_ms: 10500.0, end_ms: 10500.0, channel: 0, key: 62, velocity: 0.8, start_tick: -1.0, recorded: false },
            Entry { start_ms: 11000.0, end_ms: -1.0,    channel: 0, key: 64, velocity: 0.8, start_tick: -1.0, recorded: false }, // still held: left out
            Entry { start_ms: 30000.0, end_ms: 30500.0, channel: 3, key: 67, velocity: 0.4, start_tick: -1.0, recorded: false }, // 19.5 s after the previous note ended: gap becomes two bars
        ];
        let mut o = DumpOptions { minutes: 5.0, bpm: 120.0, beats_per_bar: 4, beat_unit: 4, min_length: TICKS_PER_STEP / 6 };
        let n = dump(&log, &o);
        assert_eq!(n.len(), 3);
        assert!(n[0].start == 0 && n[0].length == 480 && n[0].key == 60);
        assert!(n[1].start == 960 && n[1].length == TICKS_PER_STEP / 6);
        // the previous notes cover until tick 960 + 40; two bars (2 x 4 x 960) later
        assert!(n[2].start == 1000 + 2 * 4 * PPQ && n[2].channel == 3 && (n[2].velocity - 0.4).abs() < 1e-6);
        // a short gap stays as played
        let close = vec![
            Entry { start_ms: 0.0, end_ms: 500.0, channel: 0, key: 60, velocity: 1.0, start_tick: -1.0, recorded: false },
            Entry { start_ms: 1000.0, end_ms: 1500.0, channel: 0, key: 62, velocity: 1.0, start_tick: -1.0, recorded: false },
        ];
        let n = dump(&close, &o);
        assert!(n.len() == 2 && n[1].start == 1920);
        // the window reaches back from the end of the last note: one minute keeps only the last phrase
        let long_ago = vec![
            Entry { start_ms: 0.0, end_ms: 500.0, channel: 0, key: 60, velocity: 1.0, start_tick: -1.0, recorded: false },
            Entry { start_ms: 200000.0, end_ms: 200500.0, channel: 0, key: 62, velocity: 1.0, start_tick: -1.0, recorded: false },
        ];
        o.minutes = 1.0;
        let n = dump(&long_ago, &o);
        assert!(n.len() == 1 && n[0].key == 62 && n[0].start == 0);
        assert!(dump(&[], &o).is_empty());
    }
}

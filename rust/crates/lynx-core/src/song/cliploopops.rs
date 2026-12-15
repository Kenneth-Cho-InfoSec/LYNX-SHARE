//! Three Clip View commands on a MIDI clip of the clip grid (round gap190og): Duplicate Loop, Crop Clip, and the
//! Velocity lane's Randomize. Port of `core/ClipLoopOps.h`.

use super::automation::PatternEvent;
use super::clip::{Clip, ClipKind};
use super::note::Note;
use super::pattern::Pattern;
use super::song::Song;

/// The span a MIDI clip plays: [from, to) in pattern ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl Span {
    pub fn length(&self) -> i64 {
        self.to - self.from
    }
}

pub fn span_of(c: &Clip) -> Span {
    let from = c.offset.max(0);
    Span { from, to: from + c.length.max(1) }
}

pub fn can_edit(c: &Clip, song: &Song) -> bool {
    c.kind == ClipKind::Pattern && c.length > 0 && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len()
}

fn sort_events(p: &mut Pattern) {
    for lane in p.events.iter_mut() {
        lane.events.sort_by_key(|e| e.tick); // stable, as std::stable_sort
        // one event per tick: the one written last wins
        let mut kept: Vec<PatternEvent> = Vec::with_capacity(lane.events.len());
        for e in lane.events.drain(..) {
            if let Some(last) = kept.last_mut()
                && last.tick == e.tick
            {
                *last = e;
            } else {
                kept.push(e);
            }
        }
        lane.events = kept;
    }
}

fn sort_notes(p: &mut Pattern) {
    p.notes.edit().sort_by_key(|n| n.start);
}

/// Duplicate Loop: the loop's notes and pattern events are copied right after it, everything to the right moves on
/// by the loop's length, and the loop becomes twice as long. False (nothing changed) for a non-MIDI clip.
pub fn duplicate_loop(song: &mut Song, c: &mut Clip) -> bool {
    if !can_edit(c, song) {
        return false;
    }
    let span = span_of(c);
    let shift = span.length();
    let p = &mut song.patterns[c.pattern as usize];
    let mut copies: Vec<Note> = Vec::new();
    for n in p.notes.edit().iter_mut() {
        if n.start >= span.to {
            n.start += shift;
        } else if n.start >= span.from {
            let mut copy = n.clone();
            copy.start += shift;
            copies.push(copy);
        }
    }
    p.notes.edit().extend(copies);
    sort_notes(p);
    for lane in p.events.iter_mut() {
        let mut event_copies: Vec<PatternEvent> = Vec::new();
        for e in lane.events.iter_mut() {
            if e.tick >= span.to {
                e.tick += shift;
            } else if e.tick >= span.from {
                event_copies.push(PatternEvent { tick: e.tick + shift, value: e.value });
            }
        }
        lane.events.extend(event_copies);
    }
    sort_events(p);
    if p.set_length() > 0 {
        // (round 190uf: a draft length with notes is automatic)
        p.length_ticks = p.length_ticks.max(span.to) + shift;
    }
    c.offset = span.from;
    c.length = 2 * shift;
    true
}

/// Crop Clip: the MIDI data outside the clip's span goes; a note that runs past the end is cut there. The span then
/// starts the pattern. False for a non-MIDI clip.
pub fn crop_clip(song: &mut Song, c: &mut Clip) -> bool {
    if !can_edit(c, song) {
        return false;
    }
    let span = span_of(c);
    let p = &mut song.patterns[c.pattern as usize];
    let mut kept: Vec<Note> = Vec::new();
    for mut n in p.notes.edit().drain(..) {
        if n.start < span.from || n.start >= span.to {
            continue;
        }
        n.length = n.length.min(span.to - n.start);
        n.start -= span.from;
        kept.push(n);
    }
    *p.notes.edit() = kept;
    sort_notes(p);
    for lane in p.events.iter_mut() {
        lane.events = lane
            .events
            .iter()
            .filter(|e| e.tick >= span.from && e.tick < span.to)
            .map(|e| PatternEvent { tick: e.tick - span.from, value: e.value })
            .collect();
    }
    p.length_ticks = span.length();
    c.offset = 0;
    c.length = span.length();
    true
}

/// MT19937 (the C++ `std::mt19937` the reference used; the uniform mapping below takes whole steps in range).
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7FFF_FFFF);
            self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 == 1 { 0x9908_B0DF } else { 0 };
        }
        self.index = 0;
    }

    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^= y >> 18;
        y
    }

    /// A whole number in [-amount, amount] (the reference's uniform_int_distribution range).
    fn step_in(&mut self, amount: i32) -> i32 {
        let range = (2 * amount + 1) as u32;
        // rejection sampling without modulo bias (libstdc++ discards the tail likewise)
        let limit = u32::MAX - u32::MAX % range;
        loop {
            let v = self.next_u32();
            if v < limit {
                return (v % range) as i32 - amount;
            }
        }
    }
}

/// The Velocity lane's Randomize: every note of `indices` moves by a whole number of velocity steps between 0 and
/// `amount` (0..=127, the reference's 1..127 scale), staying within 1..127. Same seed, same result.
pub fn randomize_velocity(p: &mut Pattern, indices: &[i32], amount: i32, seed: u32) {
    let amount = amount.clamp(0, 127);
    if amount == 0 {
        return;
    }
    let mut random = Mt19937::new(seed);
    for &i in indices {
        if i < 0 || (i as usize) >= p.notes.len() {
            continue;
        }
        let n = &mut p.notes.edit()[i as usize];
        let steps = (n.velocity.clamp(0.0, 1.0) * 127.0).round() as i32;
        let step = random.step_in(amount);
        n.velocity = (steps + step).clamp(1, 127) as f32 / 127.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::PatternEvents;
    use crate::song::meter::PPQ;

    fn note(start: i64, length: i64, key: i32, velocity: f32) -> Note {
        Note { start, length, key, velocity, ..Default::default() }
    }

    fn song(notes: Vec<Note>) -> Song {
        let mut s = Song::default();
        let mut p = Pattern::default();
        p.notes = crate::cowvector::CowVector::from_vec(notes);
        p.sort_notes();
        s.patterns = vec![p];
        s
    }

    fn clip(offset: i64, length: i64) -> Clip {
        Clip { pattern: 0, offset, length, ..Default::default() }
    }

    fn starts(p: &Pattern) -> String {
        p.notes
            .iter()
            .map(|n| format!("{}:{}", n.start, n.key))
            .collect::<Vec<_>>()
            .join(",")
    }

    // gap190og_duplicate_loop_copies_the_loop_and_moves_what_follows
    #[test]
    fn duplicate_loop_copies_the_loop_and_moves_what_follows() {
        let bar = 4 * PPQ;
        let mut s = song(vec![
            note(0, 240, 60, 0.78),
            note(2 * PPQ, 240, 62, 0.78),
            note(bar + PPQ, 240, 64, 0.78),
        ]);
        let mut c = clip(0, bar);
        assert!(duplicate_loop(&mut s, &mut c));
        assert_eq!(starts(&s.patterns[0]), "0:60,1920:62,3840:60,5760:62,8640:64");
        assert_eq!((c.offset, c.length), (0, 2 * bar));

        let mut s2 = song(vec![
            note(0, 240, 48, 0.78),
            note(bar, 240, 60, 0.78),
            note(bar + 3 * PPQ, 2 * PPQ, 61, 0.78),
            note(2 * bar, 240, 70, 0.78),
        ]);
        let mut c2 = clip(bar, bar);
        s2.patterns[0].length_ticks = 3 * bar;
        assert!(duplicate_loop(&mut s2, &mut c2));
        assert_eq!(starts(&s2.patterns[0]), "0:48,3840:60,6720:61,7680:60,10560:61,11520:70");
        assert_eq!(s2.patterns[0].notes[2].length, 2 * PPQ);
        assert_eq!(s2.patterns[0].notes[4].length, 2 * PPQ);
        assert_eq!((c2.offset, c2.length, s2.patterns[0].length_ticks), (bar, 2 * bar, 4 * bar));

        let mut s3 = song(vec![note(0, 240, 60, 0.78)]);
        s3.patterns[0].events.push(PatternEvents {
            target: Default::default(),
            events: vec![
                PatternEvent { tick: 0, value: 0.1 },
                PatternEvent { tick: PPQ, value: 0.2 },
                PatternEvent { tick: bar + 10, value: 0.9 },
            ],
        });
        let mut c3 = clip(0, bar);
        assert!(duplicate_loop(&mut s3, &mut c3));
        let ev = &s3.patterns[0].events[0].events;
        assert_eq!(ev.len(), 5);
        assert_eq!((ev[0].tick, ev[1].tick, ev[2].tick), (0, PPQ, bar));
        assert_eq!(ev[2].value, 0.1);
        assert_eq!((ev[3].tick, ev[4].tick), (bar + PPQ, 2 * bar + 10));
        assert_eq!(ev[4].value, 0.9);

        // twice: four bars, the right note moved on again
        assert!(duplicate_loop(&mut s, &mut c));
        assert_eq!(c.length, 4 * bar);
        assert_eq!(s.patterns[0].notes.len(), 9);
        assert_eq!(s.patterns[0].notes.back().unwrap().start, 4 * bar + PPQ);

        // not a MIDI clip: nothing changes
        let mut audio = clip(0, bar);
        audio.kind = ClipKind::Audio;
        let before: Vec<Note> = s.patterns[0].notes.iter().cloned().collect();
        assert!(!duplicate_loop(&mut s, &mut audio));
        assert_eq!(s.patterns[0].notes.iter().cloned().collect::<Vec<_>>(), before);
        assert_eq!(audio.length, bar);
        let mut missing = clip(0, bar);
        missing.pattern = 7;
        assert!(!duplicate_loop(&mut s, &mut missing));
    }

    // gap190og_crop_clip_keeps_only_the_loop
    #[test]
    fn crop_clip_keeps_only_the_loop() {
        let bar = 4 * PPQ;
        let mut s = song(vec![
            note(0, 240, 48, 0.78),
            note(bar - 240, 480, 49, 0.78),
            note(bar + 480, 240, 60, 0.78),
            note(2 * bar - 240, 960, 62, 0.78),
            note(2 * bar, 240, 70, 0.78),
        ]);
        s.patterns[0].events.push(PatternEvents {
            target: Default::default(),
            events: vec![
                PatternEvent { tick: 10, value: 0.1 },
                PatternEvent { tick: bar + 20, value: 0.5 },
                PatternEvent { tick: 2 * bar, value: 0.9 },
            ],
        });
        let mut c = clip(bar, bar);
        assert!(crop_clip(&mut s, &mut c));
        assert_eq!(starts(&s.patterns[0]), "480:60,3600:62");
        assert_eq!(s.patterns[0].notes[1].length, 240);
        assert_eq!(s.patterns[0].events[0].events.len(), 1);
        assert_eq!(s.patterns[0].events[0].events[0].tick, 20);
        assert_eq!((c.offset, c.length, s.patterns[0].length_ticks), (0, bar, bar));
        // cropping again changes nothing
        let once: Vec<Note> = s.patterns[0].notes.iter().cloned().collect();
        assert!(crop_clip(&mut s, &mut c));
        assert_eq!(s.patterns[0].notes.iter().cloned().collect::<Vec<_>>(), once);
        assert_eq!((c.offset, c.length), (0, bar));
        let mut audio = clip(0, bar);
        audio.kind = ClipKind::Audio;
        assert!(!crop_clip(&mut s, &mut audio));
    }

    // gap190og_velocity_randomize_moves_by_at_most_the_amount
    #[test]
    fn velocity_randomize_moves_by_at_most_the_amount() {
        let mut p = Pattern::default();
        *p.notes.edit() = (0..64)
            .map(|i| note(i * 240, 240, 60, (1 + (i * 2) % 127) as f32 / 127.0))
            .collect();
        let before: Vec<Note> = p.notes.iter().cloned().collect();
        let all: Vec<i32> = (0..64).collect();
        randomize_velocity(&mut p, &all, 10, 7);
        let mut moved = 0;
        for i in 0..64 {
            let a = (before[i].velocity * 127.0).round() as i32;
            let b = (p.notes[i].velocity * 127.0).round() as i32;
            assert!((b - a).abs() <= 10 && (1..=127).contains(&b));
            if a != b {
                moved += 1;
            }
            assert!((p.notes[i].velocity * 127.0 - b as f32).abs() < 1e-3);
        }
        assert!(moved > 40, "moved {moved}");
        // the same seed gives the same result; amount 0 changes nothing; only the notes asked for change
        let mut q = Pattern::default();
        *q.notes.edit() = before.clone();
        randomize_velocity(&mut q, &all, 10, 7);
        assert_eq!(q.notes.iter().cloned().collect::<Vec<_>>(), p.notes.iter().cloned().collect::<Vec<_>>());
        *q.notes.edit() = before.clone();
        randomize_velocity(&mut q, &all, 0, 7);
        assert_eq!(q.notes.iter().cloned().collect::<Vec<_>>(), before);
        randomize_velocity(&mut q, &[3, 5], 127, 1);
        for i in 0..64 {
            if i != 3 && i != 5 {
                assert_eq!(q.notes[i], before[i]);
            }
        }
        // the extremes stay on 1..127 with the largest amount
        let mut edge = Pattern::default();
        *edge.notes.edit() = vec![note(0, 240, 60, 1.0 / 127.0), note(240, 240, 60, 1.0)];
        for seed in 1..50u32 {
            randomize_velocity(&mut edge, &[0, 1], 127, seed);
            for n in edge.notes.iter() {
                assert!(n.velocity >= 1.0 / 127.0 - 1e-6 && n.velocity <= 1.0 + 1e-6);
            }
        }
    }
}

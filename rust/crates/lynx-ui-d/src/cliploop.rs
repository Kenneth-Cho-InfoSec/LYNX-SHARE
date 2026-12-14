//! The Clip View's loop commands on a MIDI clip: Duplicate Loop, Crop Clip and the Velocity lane's
//! Randomize. Port of `src/core/ClipLoopOps.h`. Pure model work; no JUCE.

use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Clip, ClipKind, PatternEvent, Song};

/// The span a MIDI clip plays: `[from, to)` in pattern ticks (the loop brace with Loop on, Start..End
/// with it off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl Span {
    pub fn length(self) -> i64 {
        self.to - self.from
    }
}

/// The clip's span, clamped like the C++ (`offset` at least 0, length at least 1).
pub fn span_of(c: &Clip) -> Span {
    let from = c.offset.max(0);
    Span { from, to: from + c.length.max(1) }
}

/// Whether the clip is a MIDI clip this module can edit.
pub fn can_edit(c: &Clip, song: &Song) -> bool {
    c.kind == ClipKind::Pattern && c.length > 0 && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len()
}

/// Sorts a pattern's event lanes by tick, one event per tick (the one written last wins).
fn sort_events(p: &mut Pattern) {
    for lane in &mut p.events {
        lane.events.sort_by_key(|e| e.tick); // stable: equal ticks keep their order
        let mut kept: Vec<PatternEvent> = Vec::with_capacity(lane.events.len());
        for e in lane.events.iter().cloned() {
            match kept.last_mut() {
                Some(last) if last.tick == e.tick => *last = e,
                _ => kept.push(e),
            }
        }
        lane.events = kept;
    }
}

/// Duplicate Loop: the loop's notes (those that start in it) and pattern events are copied right after
/// it, everything to the right moves on by the loop's length, and the loop becomes twice as long.
/// Returns false (nothing changed) for a clip that is not a MIDI clip.
pub fn duplicate_loop(song: &mut Song, c: &mut Clip) -> bool {
    if !can_edit(c, song) {
        return false;
    }
    let p = &mut song.patterns[c.pattern as usize];
    let span = span_of(c);
    let shift = span.length();

    let mut copies = Vec::new();
    for n in p.notes.iter_mut() {
        if n.start >= span.to {
            n.start += shift;
        } else if n.start >= span.from {
            let mut copy = n.clone();
            copy.start += shift;
            copies.push(copy);
        }
    }
    p.notes.extend(copies);
    p.sort_notes();

    for lane in &mut p.events {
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
        // a draft length with notes is automatic
        p.length_ticks = p.length_ticks.max(span.to) + shift;
    }
    c.offset = span.from;
    c.length = 2 * shift;
    true
}

/// Crop Clip: the MIDI data outside the clip's span goes, a note running past the end is cut there,
/// and the span then starts the pattern. Returns false for a clip that is not a MIDI clip.
pub fn crop_clip(song: &mut Song, c: &mut Clip) -> bool {
    if !can_edit(c, song) {
        return false;
    }
    let p = &mut song.patterns[c.pattern as usize];
    let span = span_of(c);

    let mut kept = Vec::with_capacity(p.notes.len());
    for mut n in p.notes.iter().cloned() {
        if n.start < span.from || n.start >= span.to {
            continue;
        }
        n.length = n.length.min(span.to - n.start);
        n.start -= span.from;
        kept.push(n);
    }
    p.notes.assign(kept);
    p.sort_notes();

    for lane in &mut p.events {
        lane.events.retain(|e| e.tick >= span.from && e.tick < span.to);
        for e in &mut lane.events {
            e.tick -= span.from;
        }
    }
    p.length_ticks = span.length();
    c.offset = 0;
    c.length = span.length();
    true
}

/// MT19937, the generator the C++ uses (`std::mt19937`).
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1_812_433_253u32
                .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
            self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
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
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// An integer in `[-amount, amount]`, as libstdc++'s `uniform_int_distribution` draws it.
    fn by(&mut self, amount: i32) -> i32 {
        let range = (2 * amount + 1) as u32;
        // libstdc++: scaling = urngrange / range; reject v >= range * scaling; result = v / scaling
        let scaling = u32::MAX / range;
        let past = range * scaling;
        loop {
            let v = self.next_u32();
            if v < past {
                return (v / scaling) as i32 - amount;
            }
        }
    }
}

/// The Velocity lane's Randomize: every note of `indices` moves up or down by a whole number of
/// velocity steps between 0 and `amount` (0..127), staying within 1..127.
pub fn randomize_velocity(p: &mut Pattern, indices: &[usize], amount: i32, seed: u32) {
    let amount = amount.clamp(0, 127);
    if amount == 0 {
        return;
    }
    let mut random = Mt19937::new(seed);
    for &i in indices {
        if i >= p.notes.len() {
            continue;
        }
        let n = &mut p.notes[i];
        let steps = ((n.velocity.clamp(0.0, 1.0) * 127.0).round() as i32).clamp(0, 127);
        n.velocity = (steps + random.by(amount)).clamp(1, 127) as f32 / 127.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::{Note, PatternEvents};

    fn note(start: i64, length: i64, key: i32) -> Note {
        Note { start, length, key, velocity: 0.78, ..Note::default() }
    }

    fn song_with(notes: Vec<Note>) -> Song {
        let mut s = Song::default();
        s.patterns.clear();
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.assign(notes);
        s.patterns[0].sort_notes();
        s
    }

    fn clip(offset: i64, length: i64) -> Clip {
        Clip { pattern: 0, offset, length, ..Clip::default() }
    }

    fn starts(p: &Pattern) -> String {
        p.notes.iter().map(|n| format!("{}:{}", n.start, n.key)).collect::<Vec<_>>().join(",")
    }

    #[test]
    fn duplicate_loop_copies_the_loop_and_moves_what_follows() {
        let bar = 4 * PPQ;
        // a one-bar loop at the start: notes at 0 and beat 2 inside, one at bar 1 beat 2 right of it
        let mut s = song_with(vec![note(0, 240, 60), note(2 * PPQ, 240, 62), note(bar + PPQ, 240, 64)]);
        let mut c = clip(0, bar);
        assert!(duplicate_loop(&mut s, &mut c));
        assert_eq!(starts(&s.patterns[0]), "0:60,1920:62,3840:60,5760:62,8640:64");
        assert_eq!((c.offset, c.length), (0, 2 * bar));

        // a loop that does not start the pattern: what lies before it stays, a note crossing the end is copied whole
        let mut s2 = song_with(vec![note(0, 240, 48), note(bar, 240, 60), note(bar + 3 * PPQ, 2 * PPQ, 61), note(2 * bar, 240, 70)]);
        let mut c2 = clip(bar, bar);
        s2.patterns[0].length_ticks = 3 * bar;
        assert!(duplicate_loop(&mut s2, &mut c2));
        assert_eq!(starts(&s2.patterns[0]), "0:48,3840:60,6720:61,7680:60,10560:61,11520:70");
        assert_eq!(s2.patterns[0].notes[2].length, 2 * PPQ);
        assert_eq!(s2.patterns[0].notes[4].length, 2 * PPQ);
        assert_eq!((c2.offset, c2.length), (bar, 2 * bar));
        assert_eq!(s2.patterns[0].length_ticks, 4 * bar);

        // a pattern's events go the same way (one per tick)
        let mut s3 = song_with(vec![note(0, 240, 60)]);
        let mut lane = PatternEvents::default();
        lane.events = vec![
            PatternEvent { tick: 0, value: 0.1 },
            PatternEvent { tick: PPQ, value: 0.2 },
            PatternEvent { tick: bar + 10, value: 0.9 },
        ];
        s3.patterns[0].events.push(lane);
        let mut c3 = clip(0, bar);
        assert!(duplicate_loop(&mut s3, &mut c3));
        let ev = &s3.patterns[0].events[0].events;
        assert_eq!(ev.len(), 5);
        assert_eq!((ev[0].tick, ev[1].tick), (0, PPQ));
        assert_eq!((ev[2].tick, ev[2].value), (bar, 0.1));
        assert_eq!(ev[3].tick, bar + PPQ);
        assert_eq!((ev[4].tick, ev[4].value), (2 * bar + 10, 0.9));

        // twice: four bars, the right note moved on again
        assert!(duplicate_loop(&mut s, &mut c));
        assert_eq!(c.length, 4 * bar);
        assert_eq!(s.patterns[0].notes.len(), 9);
        assert_eq!(s.patterns[0].notes.back().unwrap().start, 4 * bar + PPQ);

        // not a MIDI clip: nothing changes
        let mut audio = clip(0, bar);
        audio.kind = ClipKind::Audio;
        let before = s.patterns[0].notes.clone();
        assert!(!duplicate_loop(&mut s, &mut audio));
        assert_eq!(s.patterns[0].notes, before);
        assert_eq!(audio.length, bar);
        let mut missing = clip(0, bar);
        missing.pattern = 7;
        assert!(!duplicate_loop(&mut s, &mut missing));
    }

    #[test]
    fn crop_clip_keeps_only_the_loop() {
        let bar = 4 * PPQ;
        // loop = bar 2: a note before it, one inside, one running past the end, one after it
        let mut s = song_with(vec![
            note(0, 240, 48),
            note(bar - 240, 480, 49),
            note(bar + 480, 240, 60),
            note(2 * bar - 240, 960, 62),
            note(2 * bar, 240, 70),
        ]);
        let mut lane = PatternEvents::default();
        lane.events = vec![
            PatternEvent { tick: 10, value: 0.1 },
            PatternEvent { tick: bar + 20, value: 0.5 },
            PatternEvent { tick: 2 * bar, value: 0.9 },
        ];
        s.patterns[0].events.push(lane);
        let mut c = clip(bar, bar);
        assert!(crop_clip(&mut s, &mut c));
        assert_eq!(starts(&s.patterns[0]), "480:60,3600:62");
        assert_eq!(s.patterns[0].notes[1].length, 240); // cut at the loop's end
        assert_eq!(s.patterns[0].events[0].events.len(), 1);
        assert_eq!(s.patterns[0].events[0].events[0].tick, 20);
        assert_eq!((c.offset, c.length), (0, bar));
        assert_eq!(s.patterns[0].length_ticks, bar);

        // cropping again changes nothing
        let once = s.patterns[0].notes.clone();
        assert!(crop_clip(&mut s, &mut c));
        assert_eq!(s.patterns[0].notes, once);
        assert_eq!((c.offset, c.length), (0, bar));

        let mut audio = clip(0, bar);
        audio.kind = ClipKind::Audio;
        assert!(!crop_clip(&mut s, &mut audio));
    }

    #[test]
    fn velocity_randomize_draw_matches_libstdcxx() {
        // std::mt19937(7) + std::uniform_int_distribution<int>(-10, 10), as the C++ uses
        let mut r = Mt19937::new(7);
        let got: Vec<i32> = (0..12).map(|_| r.by(10)).collect();
        assert_eq!(got, vec![-9, -6, 6, -4, -1, 10, 5, -1, 10, -4, 1, -5]);
    }

    #[test]
    fn velocity_randomize_moves_by_at_most_the_amount() {
        let mut p = Pattern::default();
        for i in 0..64 {
            let mut n = note(i * 240, 240, 60);
            n.velocity = (1 + (i * 2) % 127) as f32 / 127.0;
            p.notes.push(n);
        }
        let before = p.notes.clone();
        let all: Vec<usize> = (0..64).collect();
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
        assert!(moved > 40);

        // the same seed gives the same result; amount 0 changes nothing; only the notes asked for change
        let mut q = Pattern::default();
        q.notes.assign(before.vec().to_vec());
        randomize_velocity(&mut q, &all, 10, 7);
        assert_eq!(q.notes, p.notes);
        q.notes.assign(before.vec().to_vec());
        randomize_velocity(&mut q, &all, 0, 7);
        assert_eq!(q.notes, before);
        randomize_velocity(&mut q, &[3, 5], 127, 1);
        for i in 0..64 {
            if i != 3 && i != 5 {
                assert_eq!(q.notes[i], before[i]);
            }
        }

        // the extremes stay on 1..127 with the largest amount
        for seed in 1..50 {
            let mut edge = Pattern::default();
            edge.notes.push(note(0, 240, 60));
            edge.notes[0].velocity = 1.0 / 127.0;
            edge.notes.push(note(240, 240, 60));
            edge.notes[1].velocity = 1.0;
            randomize_velocity(&mut edge, &[0, 1], 127, seed);
            for n in edge.notes.iter() {
                assert!(n.velocity >= 1.0 / 127.0 - 1e-6 && n.velocity <= 1.0 + 1e-6);
            }
        }
    }

    #[test]
    fn span_clamps_and_can_edit_checks_the_clip() {
        assert_eq!(span_of(&clip(-100, 0)), Span { from: 0, to: 1 });
        assert_eq!(span_of(&clip(100, 500)).length(), 500);
        let s = song_with(vec![]);
        assert!(can_edit(&clip(0, 1), &s));
        assert!(!can_edit(&clip(0, 0), &s));
        assert!(!can_edit(&clip(0, 1), &Song::default()));
    }
}

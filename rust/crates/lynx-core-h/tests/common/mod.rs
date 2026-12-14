//! Helpers shared by the MIDI Transformation tests ported from `tests/MidiTools*Tests.inc`.

#![allow(dead_code)]

use lynx_core::song::note::Note;
use lynx_core_h::midi_tools::{Notes, PPQ};

// A tiny deterministic generator, so the property tests run fixed sequences rather than random ones.
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    pub fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

// Live's saved note: "time, key, length, velocity" in beats and 1..127
pub type Live = (f64, i32, f64, f64);

pub const GRID: i64 = PPQ / 4; // the clips' grid was 1/16

pub fn note(beats: f64, key: i32, length_beats: f64, velocity: i32) -> Note {
    let mut n = Note::default();
    n.start = (beats * PPQ as f64).round() as i64;
    n.length = (length_beats * PPQ as f64).round() as i64;
    n.key = key;
    n.velocity = velocity as f32 / 127.0;
    n.release = 64.0 / 127.0;
    n
}

pub fn notes(live: &[Live]) -> Notes {
    live.iter().map(|&(t, k, l, v)| note(t, k, l, v.round() as i32)).collect()
}

// the clip every tool got: a C major chord, then D, F, A, C
pub fn input() -> Notes {
    vec![
        note(0.0, 60, 1.0, 100),
        note(0.0, 64, 1.0, 100),
        note(0.0, 67, 1.0, 100),
        note(1.0, 62, 0.5, 80),
        note(2.0, 65, 0.5, 90),
        note(2.5, 69, 0.25, 70),
        note(3.0, 72, 1.0, 110),
    ]
}

pub fn seven() -> Notes {
    input()
}

// true when `got` is Live's note list: same order (time, then key), times and lengths within a tick,
// velocity within 0.01
pub fn same(got: &[Note], live: &[Live]) -> bool {
    if got.len() != live.len() {
        println!("  {} notes, Live has {}", got.len(), live.len());
        return false;
    }
    let mut live = live.to_vec();
    live.sort_by(|a, b| {
        let ta = (a.0 * PPQ as f64).round() as i64;
        let tb = (b.0 * PPQ as f64).round() as i64;
        if ta != tb { ta.cmp(&tb) } else { a.1.cmp(&b.1) }
    });
    for (i, (g, l)) in got.iter().zip(live.iter()).enumerate() {
        let ok = (g.start as f64 - l.0 * PPQ as f64).abs() <= 1.0
            && g.key == l.1
            && (g.length as f64 - l.2 * PPQ as f64).abs() <= 1.0
            && (g.velocity as f64 * 127.0 - l.3).abs() <= 0.01;
        if !ok {
            println!(
                "  note {}: {}:{}/{}/{}, Live {}:{}/{}/{}",
                i,
                g.start as f64 / PPQ as f64,
                g.key,
                g.length as f64 / PPQ as f64,
                g.velocity as f64 * 127.0,
                l.0,
                l.1,
                l.2,
                l.3
            );
            return false;
        }
    }
    true
}

//! Port of `src/core/MidiPreview.h`: a MIDI file selected in the Browser heard on the selected channel at
//! the project's tempo. The notes become timed note-ons / note-offs and a [`Player`] hands them over as
//! the time comes. Used by `src/ui/BrowserQol190qi.inc`; sending the notes to the engine stays the host.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use lynx_core::song::{Note, PPQ};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// The owner's switch (Settings › LYNX extras, "browser.midiPreview"): off, a MIDI file plays nothing.
pub fn enabled() -> bool {
    ENABLED.load(AtomicOrdering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, AtomicOrdering::Relaxed);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// From the preview's start.
    pub ms: f64,
    pub key: i32,
    pub velocity: f32,
    pub on: bool,
}

/// The file's notes (tracks merged) as timed events from the first note on (the silence before it is
/// skipped), at most `max_seconds` long (the notes still sounding then end there).
pub fn schedule(notes: &[Note], bpm: f64, max_seconds: f64) -> Vec<Event> {
    let mut out = Vec::new();
    if notes.is_empty() || bpm <= 0.0 {
        return out;
    }
    let mut first = i64::MAX;
    for n in notes {
        if !n.muted {
            first = first.min(n.start);
        }
    }
    if first == i64::MAX {
        return out; // every note muted
    }
    let tick_ms = |ticks: i64| ticks as f64 * 60000.0 / (bpm * PPQ as f64);
    let limit = max_seconds * 1000.0;
    for n in notes {
        if n.muted || n.key < 0 || n.key > 127 {
            continue;
        }
        let on = tick_ms(n.start - first);
        if on >= limit {
            continue;
        }
        let off = tick_ms(n.start - first + n.length.max(1)).min(limit);
        out.push(Event { ms: on, key: n.key, velocity: n.velocity.clamp(0.01, 1.0), on: true });
        out.push(Event { ms: off, key: n.key, velocity: 0.0, on: false });
    }
    // In time order; at the same time an off first (a repeated key restarts cleanly).
    out.sort_by(|a, b| {
        a.ms.partial_cmp(&b.ms)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| match (a.on, b.on) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            })
    });
    out
}

pub fn length_ms(events: &[Event]) -> f64 {
    events.last().map_or(0.0, |e| e.ms)
}

/// Plays a schedule: [`advance`](Player::advance) hands over every event due by `now` (ms since the
/// preview started); [`stop`](Player::stop) ends the notes still sounding (one off per sounding note-on
/// of each key).
#[derive(Clone, Debug, Default)]
pub struct Player {
    events: Vec<Event>,
    next: usize,
    sounding: BTreeMap<i32, i32>,
}

impl Player {
    pub fn new(events: Vec<Event>) -> Player {
        Player { events, next: 0, sounding: BTreeMap::new() }
    }

    pub fn advance(&mut self, now_ms: f64, mut send: impl FnMut(&Event)) {
        while self.next < self.events.len() && self.events[self.next].ms <= now_ms {
            let e = self.events[self.next].clone();
            self.next += 1;
            let count = self.sounding.entry(e.key).or_insert(0);
            if e.on {
                *count += 1;
            } else if *count > 0 {
                *count -= 1;
            } else {
                continue; // an off whose on was never sent
            }
            send(&e);
        }
    }

    pub fn stop(&mut self, mut send: impl FnMut(&Event)) {
        for (key, count) in std::mem::take(&mut self.sounding) {
            for _ in 0..count {
                send(&Event { ms: 0.0, key, velocity: 0.0, on: false });
            }
        }
        self.next = self.events.len();
    }

    pub fn done(&self) -> bool {
        self.next >= self.events.len()
    }

    pub fn length_ms(&self) -> f64 {
        length_ms(&self.events)
    }

    pub fn next_ms(&self) -> f64 {
        self.events.get(self.next).map_or(-1.0, |e| e.ms)
    }

    pub fn all(&self) -> &[Event] {
        &self.events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(count: usize) -> Vec<Note> {
        vec![Note::default(); count]
    }

    // tests/Picker190qiTests.inc
    #[test]
    fn picker190qi_midi_preview_schedule() {
        let mut n = notes(3);
        n[0].start = 960; // one beat of silence first: skipped
        n[0].length = 480;
        n[0].key = 60;
        n[0].velocity = 0.5;
        n[1].start = 1920;
        n[1].length = 960;
        n[1].key = 64;
        n[2].start = 1920;
        n[2].length = 480;
        n[2].key = 67;
        n[2].muted = true; // a muted note doesn't play
        let events = schedule(&n, 120.0, 30.0);
        assert_eq!(events.len(), 4);
        assert_eq!(events[0], Event { ms: 0.0, key: 60, velocity: 0.5, on: true });
        assert_eq!(events[1], Event { ms: 250.0, key: 60, velocity: 0.0, on: false });
        assert_eq!(events[2], Event { ms: 500.0, key: 64, velocity: 0.78, on: true });
        assert_eq!(events[3], Event { ms: 1000.0, key: 64, velocity: 0.0, on: false });
        assert_eq!(length_ms(&events), 1000.0);
        assert_eq!(length_ms(&schedule(&n, 60.0, 30.0)), 2000.0);
        assert_eq!(length_ms(&schedule(&n, 120.0, 0.75)), 750.0);
        assert_eq!(schedule(&n, 120.0, 0.4).len(), 2);
        assert!(schedule(&[], 120.0, 30.0).is_empty());
        let mut again = notes(2);
        again[0].start = 0;
        again[0].length = 960;
        again[1].start = 960;
        again[1].length = 960;
        let rep = schedule(&again, 120.0, 30.0);
        assert_eq!(rep.len(), 4);
        assert!(!rep[1].on && rep[2].on && rep[1].ms == rep[2].ms);

        let mut player = Player::new(events);
        let mut sent: Vec<Event> = Vec::new();
        player.advance(0.0, |e| sent.push(e.clone()));
        assert_eq!(sent.len(), 1);
        assert!(sent[0].on);
        player.advance(600.0, |e| sent.push(e.clone()));
        assert_eq!(sent.len(), 3); // the off at 250, the on at 500
        assert!(!player.done());
        player.stop(|e| sent.push(e.clone()));
        assert_eq!(sent.len(), 4);
        assert!(!sent[3].on && sent[3].key == 64);
        assert!(player.done());
        player.stop(|e| sent.push(e.clone()));
        assert_eq!(sent.len(), 4); // nothing left sounding
    }
}

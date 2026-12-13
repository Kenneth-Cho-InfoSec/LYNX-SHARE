//! Patterns: their notes, event lanes, markers and channel loop points.
//! Port of `Pattern`, `ChannelLoop` and `RackLoopMode` in `Song.h`.

use crate::cowvector::CowVector;

use super::marker::Marker;
use super::meter::{Meter, TICKS_PER_STEP};
use super::note::Note;
use super::automation::PatternEvents;

// FL's Channel Rack loop types (the Loop button's menu), per pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RackLoopMode {
    Steps = 1,    // "Loop step channels": the channels with only steps loop
    All = 2,      // "Loop all channels": every channel loops
    Advanced = 3, // "Advanced looping": each channel's own loop point
}

impl Default for RackLoopMode {
    fn default() -> Self {
        Self::Steps
    }
}

// A channel's loop point in a pattern. setting: 0 = don't loop, −1 = at the next step after its last
// note, −2 = next beat, −3 = next bar, N > 0 = every N steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ChannelLoop {
    pub channel: i32,
    pub setting: i32,
}

impl ChannelLoop {
    pub const DONT_LOOP: i32 = 0;
    pub const NEXT_STEP: i32 = -1;
    pub const NEXT_BEAT: i32 = -2;
    pub const NEXT_BAR: i32 = -3;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pattern {
    pub name: String,
    pub notes: CowVector<Note>, // sorted by start
    pub length_ticks: i64,     // 0 = automatic (rounds up to bars)
    pub colour: u32,          // 0xFFRRGGBB; 0 = automatic (by index)
    pub events: Vec<PatternEvents>,
    pub loop_on: bool,
    pub loop_mode: RackLoopMode,
    pub track_clip: bool,
    pub draft_length: bool,
    pub channel_loops: Vec<ChannelLoop>,
    pub uid: u64,
    pub markers: Vec<Marker>,
    pub loop_starter_genre: String,
    pub auto_notes: CowVector<Note>,
}

impl Pattern {
    // The pattern's set length: length_ticks, or 0 (automatic) for a draft length once the pattern has notes.
    pub fn set_length(&self) -> i64 {
        if self.draft_length && (!self.notes.is_empty() || !self.auto_notes.is_empty()) {
            0
        } else {
            self.length_ticks
        }
    }

    // Keeps the notes (and FL's automation steps) sorted by start.
    pub fn sort_notes(&mut self) {
        self.notes.edit().sort_by(|a, b| a.start.cmp(&b.start));
        if !self.auto_notes.is_empty() {
            self.auto_notes.edit().sort_by(|a, b| a.start.cmp(&b.start));
        }
    }

    // FL's steps on an automation clip row.
    pub fn has_auto_step(&self, automation: i32, step: i32) -> bool {
        let from = step as i64 * TICKS_PER_STEP;
        let to = from + TICKS_PER_STEP;
        self.auto_notes.iter().any(|n| n.channel == automation && n.start >= from && n.start < to && !n.muted)
    }

    pub fn toggle_auto_step(&mut self, automation: i32, step: i32) {
        if step < 0 || automation < 0 {
            return;
        }
        let from = step as i64 * TICKS_PER_STEP;
        let to = from + TICKS_PER_STEP;
        let on = self.has_auto_step(automation, step);
        self.auto_notes
            .edit()
            .retain(|n| !(n.channel == automation && n.start >= from && n.start < to));
        if on {
            return;
        }
        let n = Note {
            start: from,
            length: 0, // (FL's step of no length: the clip plays once)
            channel: automation,
            ..Default::default()
        };
        self.auto_notes.push(n);
        self.sort_notes();
    }

    // The pattern's playing length: the set length, else its notes rounded up to bars (at least one bar).
    pub fn effective_length(&self, meter: Meter) -> i64 {
        if let set @ 1.. = self.set_length() {
            return set;
        }
        let bar = meter.bar();
        let mut end = 0i64;
        for n in self.notes.iter().chain(self.auto_notes.iter()) {
            end = end.max(n.start + n.length.max(1));
        }
        bar.max((end + bar - 1) / bar * bar)
    }

    pub fn has_step(&self, channel: i32, step: i32) -> bool {
        let tick = step as i64 * TICKS_PER_STEP;
        self.notes.iter().any(|n| n.channel == channel && n.start == tick && !n.muted)
    }

    // FL's SetStep: `mute_removed` mutes the notes of a step turned off (and unmutes them when turned on again)
    // instead of deleting them.
    pub fn toggle_step(&mut self, channel: i32, step: i32, mute_removed: bool) {
        let tick = step as i64 * TICKS_PER_STEP;
        let on_step = |n: &Note| n.channel == channel && n.start == tick;

        if self.has_step(channel, step) {
            if mute_removed {
                for n in self.notes.edit() {
                    n.muted = n.muted || on_step(n);
                }
            } else {
                self.notes.edit().retain(|n| !on_step(n));
            }
            return;
        }

        if mute_removed && self.notes.iter().any(on_step) {
            for n in self.notes.edit() {
                if on_step(n) {
                    n.muted = false;
                }
            }
            return;
        }

        let n = Note { start: tick, channel, ..Default::default() };
        self.notes.push(n);
        self.sort_notes();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_length_yields_to_the_notes() {
        let mut p = Pattern { length_ticks: 960, draft_length: true, ..Default::default() };
        assert_eq!(p.set_length(), 960); // empty: the drawn length holds
        p.notes.push(Note::default());
        assert_eq!(p.set_length(), 0); // has notes: automatic
        p.draft_length = false;
        assert_eq!(p.set_length(), 960); // a user length always holds
        let mut a = Pattern { length_ticks: 480, draft_length: true, ..Default::default() };
        a.auto_notes.push(Note::default());
        assert_eq!(a.set_length(), 0);
    }

    #[test]
    fn loop_defaults() {
        assert_eq!(RackLoopMode::default(), RackLoopMode::Steps);
        let l = ChannelLoop::default();
        assert_eq!((l.channel, l.setting), (0, ChannelLoop::DONT_LOOP));
        assert_eq!(ChannelLoop::NEXT_BAR, -3);
    }

    #[test]
    fn effective_length_rounds_up_to_bars() {
        let meter = Meter::default();
        assert_eq!(Pattern::default().effective_length(meter), meter.bar());
        let mut p = Pattern::default();
        p.notes.push(Note { start: 100, length: 50, ..Default::default() });
        assert_eq!(p.effective_length(meter), meter.bar());
        p.notes.push(Note { start: meter.bar() + 10, length: 1, ..Default::default() });
        assert_eq!(p.effective_length(meter), 2 * meter.bar());
        p.length_ticks = 3 * meter.bar();
        assert_eq!(p.effective_length(meter), 3 * meter.bar());
    }

    #[test]
    fn steps_toggle_and_mute() {
        let mut p = Pattern::default();
        assert!(!p.has_step(2, 3));
        p.toggle_step(2, 3, false);
        assert!(p.has_step(2, 3));
        assert_eq!(p.notes.size(), 1);
        assert_eq!(p.notes[0].start, 3 * TICKS_PER_STEP);
        p.toggle_step(2, 3, false);
        assert!(!p.has_step(2, 3));
        assert!(p.notes.is_empty());

        p.toggle_step(1, 0, true);
        p.toggle_step(1, 0, true);
        assert!(!p.has_step(1, 0));
        assert!(p.notes[0].muted);
        p.toggle_step(1, 0, true);
        assert!(p.has_step(1, 0));
        assert!(!p.notes[0].muted);
        p.toggle_step(1, 0, false);
        assert!(!p.has_step(1, 0));
    }

    #[test]
    fn auto_steps_live_on_their_own_lane() {
        let mut p = Pattern::default();
        assert!(!p.has_auto_step(4, 1));
        p.toggle_auto_step(4, 1);
        assert!(p.has_auto_step(4, 1));
        assert!(p.notes.is_empty());
        assert_eq!(p.auto_notes[0].length, 0);
        p.toggle_auto_step(4, 1);
        assert!(!p.has_auto_step(4, 1));
        p.toggle_auto_step(-1, 0); // (ignored)
        p.toggle_auto_step(0, -1);
        assert!(p.auto_notes.is_empty());
    }

    #[test]
    fn notes_sort_by_start() {
        let mut p = Pattern::default();
        p.notes.push(Note { start: 30, ..Default::default() });
        p.notes.push(Note { start: 10, ..Default::default() });
        p.auto_notes.push(Note { start: 20, ..Default::default() });
        p.auto_notes.push(Note { start: 5, ..Default::default() });
        p.sort_notes();
        assert_eq!(p.notes.iter().map(|n| n.start).collect::<Vec<_>>(), vec![10, 30]);
        assert_eq!(p.auto_notes.iter().map(|n| n.start).collect::<Vec<_>>(), vec![5, 20]);
    }
}

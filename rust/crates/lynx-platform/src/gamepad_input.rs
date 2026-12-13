//! Port of the polling state machine of `src/ui/GamepadInput.cpp`: which XInput slot is read, the once-a-second search
//! while no pad is connected, the clamped time step and the change report. Reading XInput itself is OS code
//! (`cfg(windows)` in the C++); the hints overlay is drawing.

use crate::gamepad_map::{compare, Changes, State};

/// XInput's XUSER_MAX_COUNT.
pub const MAX_PADS: usize = 4;
/// Polls between searches while no pad is connected (60 a second).
pub const SEARCH_POLLS: i32 = 60;

/// The poller: the last state, the slot in use and the search countdown.
#[derive(Clone, Debug)]
pub struct GamepadPoller {
    pub last: State,
    pub pad_index: usize,
    pub search_countdown: i32,
    pub last_time: f64,
}

impl GamepadPoller {
    pub fn new(now_seconds: f64) -> Self {
        Self { last: State::default(), pad_index: 0, search_countdown: 0, last_time: now_seconds }
    }

    /// One poll: `read(slot)` is XInputGetState (None = no pad in that slot). Returns the changes, the state now, and
    /// the clamped seconds since the previous poll.
    pub fn poll(&mut self, now_seconds: f64, mut read: impl FnMut(usize) -> Option<State>) -> (Changes, State, f64) {
        let dt = (now_seconds - self.last_time).clamp(0.0, 0.25);
        self.last_time = now_seconds;
        let mut s = State::default();
        // XInputGetState on an empty slot is slow (it enumerates devices): look again once a second while none is
        // connected
        if self.last.connected {
            if let Some(state) = read(self.pad_index) {
                s = state;
            }
        }
        if !s.connected {
            self.search_countdown -= 1;
            if self.search_countdown <= 0 {
                self.search_countdown = SEARCH_POLLS;
                for i in 0..MAX_PADS {
                    if let Some(state) = read(i) {
                        if state.connected {
                            s = state;
                            self.pad_index = i;
                            break;
                        }
                    }
                }
            }
        }
        let changes = compare(&self.last, &s);
        self.last = s;
        (changes, s, dt)
    }

    /// Tests: applies a fake state now, as a real poll would.
    pub fn inject(&mut self, fake: State, seconds: f64) -> Changes {
        let changes = compare(&self.last, &fake);
        self.last = fake;
        let _ = seconds;
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(connected: bool) -> State {
        State { connected, ..State::default() }
    }

    #[test]
    fn it_finds_a_pad_then_reads_only_that_slot() {
        let mut poller = GamepadPoller::new(0.0);
        let mut asked = Vec::new();
        let (changes, state, dt) = poller.poll(1.0, |i| {
            asked.push(i);
            (i == 2).then(|| pad(true))
        });
        assert_eq!(asked, vec![0, 1, 2]); // searched in order until the pad
        assert_eq!(poller.pad_index, 2);
        assert_eq!(poller.search_countdown, SEARCH_POLLS);
        assert!(state.connected && changes.connected_changed);
        assert_eq!(dt, 0.25); // one second clamped
        asked.clear();
        let (changes, _, dt) = poller.poll(1.1, |i| {
            asked.push(i);
            Some(pad(true))
        });
        assert_eq!(asked, vec![2]); // only the pad in use
        assert!(!changes.connected_changed);
        assert!((dt - 0.1).abs() < 1e-9);
    }

    #[test]
    fn it_searches_once_a_second_while_unplugged() {
        let mut poller = GamepadPoller::new(0.0);
        // first poll finds nothing: one search
        let mut reads = 0;
        poller.poll(0.0, |_| {
            reads += 1;
            None
        });
        assert_eq!(reads, MAX_PADS);
        // the next 59 polls do not search
        for k in 1..SEARCH_POLLS {
            reads = 0;
            poller.poll(k as f64 / 60.0, |_| {
                reads += 1;
                None
            });
            assert_eq!(reads, 0, "poll {k}");
        }
        // the 60th searches again
        reads = 0;
        poller.poll(2.0, |_| {
            reads += 1;
            None
        });
        assert_eq!(reads, MAX_PADS);
    }

    #[test]
    fn a_pad_going_away_is_reported() {
        let mut poller = GamepadPoller::new(0.0);
        poller.poll(0.0, |_| Some(pad(true)));
        let (changes, state, _) = poller.poll(0.1, |_| None);
        assert!(!state.connected && changes.connected_changed);
        // a fake inject reports the same changes without the timer
        let (changes, _, _) = {
            let c = poller.inject(pad(true), 0.2);
            (c, (), ())
        };
        assert!(changes.connected_changed);
    }
}

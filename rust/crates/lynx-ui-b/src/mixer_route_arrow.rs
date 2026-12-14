//! Port of `src/core/MixerRouteArrow.h`: FL's route arrows at the foot of every Mixer strip.
//!
//! The selected track shows a downward arrow (its audio goes out); every other track an up-arrow
//! that is the Send switch from the selected track (hollow: available, lit: the selected track sends
//! here); a track that feeds the selected one shows a greyed switch (routing back would make a loop);
//! a small up-arrow above the switch says another track sends into this one ("Send in use").

use lynx_core::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing drawn (no such track).
    None,
    /// The selected track: the downward arrow.
    Out,
    /// A hollow up-arrow: a click makes the selected track send here.
    Available,
    /// A lit up-arrow: the selected track sends here.
    Routed,
    /// Greyed: this track feeds the selected one, or routing there would make a loop.
    Blocked,
}

pub fn state_of(song: &Song, selected: i32, track: i32) -> State {
    let n = song.mixer.len() as i32;
    if track < 0 || track >= n {
        return State::None;
    }
    if track == selected {
        return State::Out;
    }
    if selected <= 0 || selected >= n {
        // the Master selected (or nothing): it sends nowhere inside the Mixer
        return State::Blocked;
    }
    if song.routes(selected, track) {
        return State::Routed;
    }
    if song.can_route(selected, track) {
        State::Available
    } else {
        State::Blocked
    }
}

/// FL's "Send in use": another insert sends into `track` (the Master counts the inserts routed to it).
pub fn receives(song: &Song, track: i32) -> bool {
    (1..song.mixer.len() as i32).any(|from| from != track && song.routes(from, track))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rackmix190ioTests.inc
    #[test]
    fn rackmix190io_route_arrow_states() {
        use State::*;
        let mut s = Song::default();
        while s.mixer.len() < 6 {
            s.mixer.push(Default::default());
        }
        s.set_route(1, 3, true, 1.0); // 1 → 3
        s.set_route(3, 4, true, 1.0); // 3 → 4
        assert_eq!(state_of(&s, 3, 3), Out);
        assert_eq!(state_of(&s, 3, 4), Routed);
        assert_eq!(state_of(&s, 3, 1), Blocked); // 1 feeds 3: back to 1 would loop
        assert_eq!(state_of(&s, 3, 2), Available);
        assert_eq!(state_of(&s, 3, 0), if s.mixer[3].to_master { Routed } else { Available });
        assert_eq!(state_of(&s, 4, 1), Blocked); // 1 → 3 → 4: a loop through 3
        assert_eq!(state_of(&s, 0, 2), Blocked); // the Master sends nowhere inside the Mixer
        assert_eq!(state_of(&s, 0, 0), Out);
        assert_eq!(state_of(&s, 3, 99), None);
        assert!(receives(&s, 3) && receives(&s, 4) && !receives(&s, 2));
    }
}

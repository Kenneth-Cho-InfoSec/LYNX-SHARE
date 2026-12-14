//! FL's route arrows at the foot of every Mixer strip (round 190io, design190ia FM-32).
//! Port of `core/MixerRouteArrow.h`.

use super::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    None,      // nothing drawn (no such track)
    Out,       // the selected track: the downward arrow
    Available, // a hollow up-arrow: a click makes the selected track send here
    Routed,    // a lit up-arrow: the selected track sends here
    Blocked,   // greyed: this track feeds the selected one, or routing there would make a loop
}

pub fn of(song: &Song, selected: i32, track: i32) -> State {
    let n = song.mixer.size() as i32;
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

// FL's "Send in use": another insert sends into `track` (the Master counts the inserts routed to it).
pub fn receives(song: &Song, track: i32) -> bool {
    for from in 1..song.mixer.size() as i32 {
        if from != track && song.routes(from, track) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::mixer::MixerTrack;
    use crate::song::song::Song;
    use crate::song::values::MixerSend;

    #[test]
    fn route_arrow_states() {
        // C++: Rackmix190ioTests.inc rackmix190io_route_arrow_states
        let mut s = Song::make_default();
        while s.mixer.size() < 6 {
            s.mixer.push(MixerTrack::default());
        }
        s.set_route(1, 3, true, 0.8); // 1 -> 3
        s.set_route(3, 4, true, 0.8); // 3 -> 4
        assert_eq!(of(&s, 3, 3), State::Out);
        assert_eq!(of(&s, 3, 4), State::Routed);
        assert_eq!(of(&s, 3, 1), State::Blocked); // 1 feeds 3: back to 1 would loop
        assert_eq!(of(&s, 3, 2), State::Available);
        assert_eq!(
            of(&s, 3, 0),
            if s.mixer[3].to_master { State::Routed } else { State::Available }
        );
        assert_eq!(of(&s, 4, 1), State::Blocked); // 1 -> 3 -> 4: a loop through 3
        assert_eq!(of(&s, 0, 2), State::Blocked); // the Master sends nowhere inside the Mixer
        assert_eq!(of(&s, 0, 0), State::Out);
        assert_eq!(of(&s, 3, 99), State::None);
        assert!(receives(&s, 3) && receives(&s, 4) && !receives(&s, 2));
    }
}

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

    fn song_with_inserts(n: usize) -> Song {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(0));
        for i in 1..n {
            s.mixer.push(MixerTrack { name: format!("Insert {i}"), ..Default::default() });
        }
        s
    }

    #[test]
    fn route_arrow_states() {
        let mut s = song_with_inserts(4); // Master + 1..3
        // select insert 1: it can route to 2,3; 0 is master (blocked by selection rule? selected!=0 so master is a target)
        assert_eq!(of(&s, 1, 1), State::Out);
        assert_eq!(of(&s, 1, 2), State::Available);
        assert_eq!(of(&s, 1, 0), State::Available); // can route to master
        // make 1 -> 2
        s.mixer.edit()[1].sends.push(MixerSend { target: 2, level: 0.8, pre: false });
        s.mixer.edit()[1].to_master = false;
        assert_eq!(of(&s, 1, 2), State::Routed);
        assert!(receives(&s, 2));
        assert!(!receives(&s, 3));
        // routing 2 -> 1 would make a cycle
        assert_eq!(of(&s, 2, 1), State::Blocked);
        // master selected: no arrows offered
        assert_eq!(of(&s, 0, 2), State::Blocked);
        // out of range
        assert_eq!(of(&s, 1, 99), State::None);
    }
}

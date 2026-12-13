//! Mixer helpers. Port of `core/MixerOps.h` (the insert allocation used by the arrangement commands).

use super::meter::MAX_MIXER_TRACKS;
use super::mixer::MixerTrack;
use super::song::Song;

// How many inserts there is room for.
pub fn room_for_inserts(song: &Song) -> i32 {
    (MAX_MIXER_TRACKS - (song.mixer.size() as i32).max(1)).max(0)
}

// The insert `track`, adding blank inserts up to it.
pub fn ensure_insert(song: &mut Song, track: i32) -> i32 {
    let track = track.clamp(0, MAX_MIXER_TRACKS - 1);
    if song.mixer.is_empty() {
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(0));
    }
    while song.mixer.size() as i32 <= track {
        let name = format!("Insert {}", song.mixer.size());
        song.mixer.push(MixerTrack { name, ..Default::default() });
    }
    track
}

// Routes channel `channel` to insert `track` (0 = Master), adding the inserts up to it when needed.
pub fn route_channel(song: &mut Song, channel: i32, track: i32) {
    if channel < 0 || (channel as usize) >= song.channels.size() {
        return;
    }
    let track = ensure_insert(song, track);
    song.channels.edit()[channel as usize].mixer_track = track;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_grow_to_the_wanted_track() {
        let mut s = Song::default();
        assert_eq!(ensure_insert(&mut s, 3), 3);
        assert_eq!(s.mixer.size(), 4);
        assert_eq!(s.mixer[0].name, "Master");
        assert_eq!(s.mixer[3].name, "Insert 3");
        assert_eq!(room_for_inserts(&s), MAX_MIXER_TRACKS - 4);
        s.channels.push(Default::default());
        route_channel(&mut s, 0, 5);
        assert_eq!(s.channels[0].mixer_track, 5);
        assert_eq!(s.mixer.size(), 6);
        route_channel(&mut s, 9, 1); // (no such channel)
        assert_eq!(s.mixer.size(), 6);
    }
}

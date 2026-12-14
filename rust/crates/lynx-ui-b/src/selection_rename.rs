//! Port of `src/core/SelectionRename.h`: F2 "Rename and color..." and the colour items act on every
//! selected track, not only the one the dialog or menu was opened on.
//!
//! FL defines it for the Mixer: the colour goes to every selected track, the typed name to the
//! dialog's track and to the selected tracks that have no name of their own. Playlist tracks and
//! channels colour every selected one and rename only the dialog's track.

use lynx_core::song::Song;

/// What a menu / dialog opened on `item` acts on: the selection when the item is in it, else the
/// item alone.
pub fn targets(item: i32, selection: &[i32]) -> Vec<i32> {
    if !selection.contains(&item) {
        return vec![item];
    }
    let mut list = selection.to_vec();
    list.sort_unstable();
    list.dedup();
    list
}

/// What the dialog changed. Only that is spread to the other targets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Result {
    pub old_name: String,
    pub new_name: String,
    pub old_colour: u32,
    pub new_colour: u32,
}

impl Result {
    pub fn name_changed(&self) -> bool {
        self.new_name != self.old_name
    }
    pub fn colour_changed(&self) -> bool {
        self.new_colour != self.old_colour
    }
}

/// The Mixer (FL-exact): `item` takes the result as before (a blank name keeps its name); the other
/// targets take the colour when it changed, and the name when it changed and they have none.
pub fn apply_to_mixer(song: &mut Song, item: i32, list: &[i32], r: &Result) {
    let count = song.mixer.len() as i32;
    if item >= 0 && item < count {
        let t = &mut song.mixer[item as usize];
        if !r.new_name.is_empty() {
            t.name = r.new_name.clone();
        }
        t.colour = r.new_colour;
    }
    for &t in list {
        if t == item || t < 0 || t >= count {
            continue;
        }
        let track = &mut song.mixer[t as usize];
        if r.colour_changed() {
            track.colour = r.new_colour;
        }
        if r.name_changed() && !r.new_name.is_empty() && track.name.is_empty() {
            track.name = r.new_name.clone();
        }
    }
}

/// Playlist tracks: `item` takes the name and colour; the other targets the colour when it changed.
pub fn apply_to_playlist_tracks(song: &mut Song, item: i32, list: &[i32], r: &Result) {
    let top = list.iter().copied().fold(item, i32::max);
    if top >= 0 && song.playlist_tracks.len() <= top as usize {
        song.playlist_tracks.resize(top as usize + 1, Default::default());
    }
    if item >= 0 {
        let t = &mut song.playlist_tracks[item as usize];
        t.name = r.new_name.clone();
        t.colour = r.new_colour;
    }
    if r.colour_changed() {
        for &t in list {
            if t != item && t >= 0 {
                song.playlist_tracks[t as usize].colour = r.new_colour;
            }
        }
    }
}

/// Channels: `item` takes the name and colour; the other targets the colour when it changed.
pub fn apply_to_channels(song: &mut Song, item: i32, list: &[i32], r: &Result) {
    let count = song.channels.len() as i32;
    if item >= 0 && item < count {
        let c = &mut song.channels[item as usize];
        c.name = r.new_name.clone();
        c.colour = r.new_colour;
    }
    if r.colour_changed() {
        for &t in list {
            if t != item && t >= 0 && t < count {
                song.channels[t as usize].colour = r.new_colour;
            }
        }
    }
}

/// A colour picked from a menu ("Change color", "Random color"): every target.
pub fn colour_mixer(song: &mut Song, list: &[i32], colour: u32) {
    for &t in list {
        if t >= 0 && t < song.mixer.len() as i32 {
            song.mixer[t as usize].colour = colour;
        }
    }
}

pub fn colour_channels(song: &mut Song, list: &[i32], colour: u32) {
    for &t in list {
        if t >= 0 && t < song.channels.len() as i32 {
            song.channels[t as usize].colour = colour;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190llTests.inc
    #[test]
    fn issues190ll_201_mixer_selection_takes_the_colour() {
        let mut s = Song::default();
        s.mixer.resize(6, Default::default());
        s.mixer[2].name = "Kick".into();
        s.mixer[3].colour = 0xff11_2233;
        let picked = targets(2, &[4, 2, 3]);
        assert_eq!(picked, vec![2, 3, 4]);
        assert_eq!(targets(1, &[2, 3]), vec![1]); // (a track outside the selection: itself alone)

        apply_to_mixer(&mut s, 2, &picked, &Result { old_name: "Kick".into(), new_name: "Drums".into(), old_colour: 0, new_colour: 0xffaa_0000 });
        assert!(s.mixer[2].name == "Drums" && s.mixer[2].colour == 0xffaa_0000);
        assert!(s.mixer[3].name == "Drums" && s.mixer[3].colour == 0xffaa_0000); // (unnamed: takes the name)
        assert!(s.mixer[4].name == "Drums" && s.mixer[4].colour == 0xffaa_0000);
        assert!(s.mixer[1].name.is_empty() && s.mixer[1].colour == 0 && s.mixer[5].colour == 0); // (not selected)

        // a named track keeps its name; a rename alone keeps the others' colours
        s.mixer[3].name = "Snare".into();
        s.mixer[4].colour = 0xff00_ff00;
        apply_to_mixer(&mut s, 2, &picked, &Result { old_name: "Drums".into(), new_name: "Perc".into(), old_colour: 0xffaa_0000, new_colour: 0xffaa_0000 });
        assert!(s.mixer[2].name == "Perc" && s.mixer[3].name == "Snare" && s.mixer[4].name == "Drums");
        assert!(s.mixer[3].colour == 0xffaa_0000 && s.mixer[4].colour == 0xff00_ff00);

        colour_mixer(&mut s, &picked, 0xff00_00ff); // "Change color..." / "Random color"
        for &t in &picked {
            assert_eq!(s.mixer[t as usize].colour, 0xff00_00ff);
        }
        assert_eq!(s.mixer[1].colour, 0);
    }

    #[test]
    fn issues190ll_201_playlist_tracks_and_channels_take_the_colour() {
        let mut s = Song::default();
        s.playlist_tracks.resize(2, Default::default());
        s.playlist_tracks[1].name = "Bass".into();
        // the dialog opened on track 1 with tracks 1, 3 and 5 selected (5 is past the stored list: it is made)
        apply_to_playlist_tracks(&mut s, 1, &[1, 3, 5], &Result { old_name: "Bass".into(), new_name: "Low end".into(), old_colour: 0, new_colour: 0xff44_5566 });
        assert!(s.playlist_tracks.len() >= 6);
        assert!(s.playlist_tracks[1].name == "Low end" && s.playlist_tracks[1].colour == 0xff44_5566);
        assert!(s.playlist_tracks[3].colour == 0xff44_5566 && s.playlist_tracks[3].name.is_empty()); // (the name stays the track's own)
        assert!(s.playlist_tracks[5].colour == 0xff44_5566 && s.playlist_tracks[0].colour == 0);
        apply_to_playlist_tracks(&mut s, 1, &[1, 3, 5], &Result { old_name: "Low end".into(), new_name: "Sub".into(), old_colour: 0xff44_5566, new_colour: 0xff44_5566 }); // (a rename alone)
        assert!(s.playlist_tracks[1].name == "Sub" && s.playlist_tracks[3].name.is_empty());

        s.channels.resize(4, Default::default());
        s.channels[0].name = "Kick".into();
        s.channels[2].name = "Hat".into();
        s.channels[3].colour = 0xff99_9999;
        apply_to_channels(&mut s, 0, &targets(0, &[0, 2]), &Result { old_name: "Kick".into(), new_name: "Kick 2".into(), old_colour: 0, new_colour: 0xff12_3456 });
        assert!(s.channels[0].name == "Kick 2" && s.channels[0].colour == 0xff12_3456);
        assert!(s.channels[2].name == "Hat" && s.channels[2].colour == 0xff12_3456);
        assert!(s.channels[1].colour == 0 && s.channels[3].colour == 0xff99_9999);
        colour_channels(&mut s, &[1, 3], 0xff00_0001);
        assert!(s.channels[1].colour == 0xff00_0001 && s.channels[3].colour == 0xff00_0001 && s.channels[0].colour == 0xff12_3456);
    }
}

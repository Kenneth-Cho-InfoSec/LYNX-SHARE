//! Port of the nested-folder helpers of `src/core/NoteEdit.cpp` (collapse, nest / unnest) and the small group
//! helpers the Playlist uses (`core/ArrangeOps.h` `groupOf`, `core/PlaylistTrackOps.cpp` `setAllGroupsCollapsed`).
//! Tests from `tests/Folders190jfTests.inc`.

use lynx_core::song::noteedit::{
    folder_depth, folder_end, folder_parent, group_header_of, is_group_header,
};
use lynx_core::song::Song;

use crate::folder_drag::{move_folder, set_depth};

/// The folder `track` is in: its header and last track (`valid`: more than the header).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub header: i32,
    pub last: i32,
}

impl Group {
    pub fn valid(&self) -> bool {
        self.header >= 0 && self.last > self.header
    }
}

pub fn group_of(song: &Song, track: i32) -> Group {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return Group::default();
    }
    let header = group_header_of(song, track);
    if header < 0 {
        return Group::default();
    }
    let last = folder_end(song, header);
    if last > header {
        Group { header, last }
    } else {
        Group::default()
    }
}

/// Collapses the group of `track` (a member's or the header's own folder).
pub fn set_group_collapsed(song: &mut Song, track: i32, collapsed: bool) {
    let header = group_header_of(song, track);
    if header < 0 {
        return;
    }
    let at = header as usize;
    if song.playlist_tracks.len() <= at {
        song.playlist_tracks.resize(at + 1, Default::default());
    }
    song.playlist_tracks[at].collapsed = collapsed;
}

/// Collapses every folder header (nested ones too).
pub fn set_all_groups_collapsed(song: &mut Song, collapsed: bool) {
    for t in 0..song.playlist_tracks.len() {
        if is_group_header(song, t as i32) {
            song.playlist_tracks[t].collapsed = collapsed;
        }
    }
}

fn grouped_flag(song: &Song, track: i32) -> bool {
    track > 0
        && (track as usize) < song.playlist_tracks.len()
        && song.playlist_tracks[track as usize].grouped
}

/// Groups `track` with the track above it (FL's gesture), then normalises.
pub fn group_with_above(song: &mut Song, track: i32) {
    if track <= 0 {
        return;
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    song.playlist_tracks[track as usize].grouped = true;
    song.playlist_tracks[track as usize].nest = 0;
    lynx_core::song::noteedit::normalize_folders(song);
}

/// Takes `track` out of its group (its members follow it), then normalises.
pub fn ungroup_track(song: &mut Song, track: i32) {
    if grouped_flag(song, track) {
        song.playlist_tracks[track as usize].grouped = false;
        song.playlist_tracks[track as usize].nest = 0;
        lynx_core::song::noteedit::normalize_folders(song);
    }
}

/// One level deeper, with its folder, under the track above. False when already one under it.
pub fn nest_track(song: &mut Song, track: i32) -> bool {
    if track <= 0 || track >= song.playlist_tracks.len() as i32 {
        return false;
    }
    if folder_depth(song, track) + 1 > folder_depth(song, track - 1) + 1 {
        return false; // (already one level under the track above)
    }
    let end = folder_end(song, track);
    for t in track..=end {
        set_depth(song, t, folder_depth(song, t) + 1);
    }
    true
}

/// Out of its folder: below the folder, one level up. False when it is in none.
pub fn unnest_track(song: &mut Song, track: i32) -> bool {
    let parent = folder_parent(song, track);
    if parent < 0 {
        return false;
    }
    let parent_end = folder_end(song, parent);
    move_folder(song, track, parent_end + 1, folder_depth(song, parent));
    true
}

/// Clone one Playlist track with the shared port (`lynx-core`'s `pltracks::cloneTracks`).
pub fn clone_track(song: &mut Song, track: i32) -> i32 {
    lynx_core::song::playlistops::pltracks::clone_tracks(song, &[track], Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::noteedit::{is_folded_away, normalize_folders};
    use lynx_core::song::playlist::PlaylistTrack;
    use lynx_core::song::Clip;

    fn folder_song(d: &[i32]) -> Song {
        let mut s = Song::default();
        s.playlist_tracks.resize(d.len(), PlaylistTrack::default());
        for (i, &depth) in d.iter().enumerate() {
            s.playlist_tracks[i].name = i.to_string();
            s.playlist_tracks[i].grouped = depth > 0;
            s.playlist_tracks[i].nest = if depth > 0 { depth - 1 } else { 0 };
        }
        s
    }

    fn depths_of(s: &Song) -> Vec<i32> {
        (0..s.playlist_tracks.len() as i32).map(|t| folder_depth(s, t)).collect()
    }

    fn names_of(s: &Song) -> String {
        s.playlist_tracks.iter().map(|t| format!("{},", t.name)).collect()
    }

    // tests/Folders190jfTests.inc: folders190jf_flat_groups_behave_as_before
    #[test]
    fn folders190jf_flat_groups_behave_as_before() {
        use lynx_core::song::noteedit::{folder_end, group_header_of, group_members, is_folded_away, is_group_header};
        // FL's groups: 0 header of 1,2; 3 alone; 4 header of 5
        let mut s = folder_song(&[0, 1, 1, 0, 0, 1]);
        assert!(is_group_header(&s, 0) && !is_group_header(&s, 1) && !is_group_header(&s, 3) && is_group_header(&s, 4));
        assert_eq!(group_header_of(&s, 2), 0);
        assert_eq!(group_header_of(&s, 3), -1);
        assert_eq!(group_header_of(&s, 5), 4);
        assert_eq!(group_members(&s, 0), vec![1, 2]);
        assert!(group_members(&s, 1).is_empty());
        assert_eq!(folder_end(&s, 0), 2);
        assert_eq!(folder_end(&s, 3), 3);
        assert!(!is_folded_away(&s, 1));
        set_group_collapsed(&mut s, 2, true);
        assert!(s.playlist_tracks[0].collapsed);
        assert!(is_folded_away(&s, 1) && is_folded_away(&s, 2) && !is_folded_away(&s, 0));
        let g = group_of(&s, 1);
        assert_eq!((g.header, g.last), (0, 2));
        assert!(!group_of(&s, 3).valid());
        assert!(!normalize_folders(&mut s));
        group_with_above(&mut s, 3);
        assert_eq!(depths_of(&s), vec![0, 1, 1, 1, 0, 1]);
        ungroup_track(&mut s, 1); // (a member leaves: 2 and 3 now follow the ungrouped 1)
        assert_eq!(depths_of(&s), vec![0, 0, 1, 1, 0, 1]);
        assert_eq!(group_header_of(&s, 2), 1);
    }

    // tests/Folders190jfTests.inc: folders190jf_nested_bus
    #[test]
    fn folders190jf_nested_bus() {
        use lynx_core::song::arrangeops::{group_bus, make_group_bus};
        use lynx_core::song::links::PlaylistTrackMode;
        // 0 outer header, 1 inner header (its own insert), 2 inner member, 3 outer member; inserts 1..4
        let mut s = folder_song(&[0, 1, 2, 1]);
        s.mixer.resize(8, Default::default());
        for t in 0..4 {
            s.playlist_tracks[t].mode = PlaylistTrackMode::Audio;
            s.playlist_tracks[t].mixer_track = t as i32 + 1;
        }
        // the inner folder's bus: 2 sums into 1's insert (2)
        assert_eq!(make_group_bus(&mut s, 2), 2);
        assert!(!s.mixer[3].to_master);
        assert_eq!(s.mixer[3].sends[0].target, 2);
        assert_eq!(group_bus(&s, 2), 2);
        // the outer folder's bus: its direct members 1 and 3 (inserts 2 and 4) sum into insert 1; 2 stays on the inner bus
        assert_eq!(make_group_bus(&mut s, 0), 1);
        assert_eq!(s.mixer[2].sends[0].target, 1);
        assert_eq!(s.mixer[4].sends[0].target, 1);
        assert_eq!(s.mixer[3].sends[0].target, 2);
        assert_eq!(group_bus(&s, 3), 1);
        assert_eq!(group_bus(&s, 2), 2);
    }

    // tests/Folders190jfTests.inc: folders190jf_nested_folders
    #[test]
    fn folders190jf_nested_folders() {        //            0  1  2  3  4  5  6
        let mut s = folder_song(&[0, 1, 2, 2, 1, 0, 1]);
        assert!(is_group_header(&s, 0) && is_group_header(&s, 1) && !is_group_header(&s, 2));
        assert_eq!(folder_parent(&s, 2), 1);
        assert_eq!(folder_parent(&s, 4), 0);
        assert_eq!(folder_parent(&s, 1), 0);
        assert_eq!(folder_parent(&s, 5), -1);
        assert_eq!(folder_end(&s, 0), 4);
        assert_eq!(folder_end(&s, 1), 3);
        assert_eq!(lynx_core::song::noteedit::folder_children(&s, 0), vec![1, 4]);
        assert_eq!(lynx_core::song::noteedit::folder_children(&s, 1), vec![2, 3]);
        assert_eq!(lynx_core::song::noteedit::group_members(&s, 0), vec![1, 2, 3, 4]);
        assert_eq!(lynx_core::song::noteedit::group_members(&s, 1), vec![2, 3]);
        assert_eq!(group_header_of(&s, 1), 1);
        assert_eq!(group_header_of(&s, 3), 1);
        assert_eq!(group_header_of(&s, 4), 0);
        // collapsing the inner folder hides 2, 3 only; the outer one hides everything under it
        set_group_collapsed(&mut s, 1, true);
        assert!(is_folded_away(&s, 2) && is_folded_away(&s, 3) && !is_folded_away(&s, 1) && !is_folded_away(&s, 4));
        s.playlist_tracks[1].collapsed = false;
        s.playlist_tracks[0].collapsed = true;
        assert!(is_folded_away(&s, 1) && is_folded_away(&s, 3) && is_folded_away(&s, 4) && !is_folded_away(&s, 5));
        // the inner folder's group: header 1 to 3
        assert_eq!(group_of(&s, 2), Group { header: 1, last: 3 });
        // Collapse all: every header, nested ones too
        set_all_groups_collapsed(&mut s, true);
        assert!(s.playlist_tracks[0].collapsed && s.playlist_tracks[1].collapsed && s.playlist_tracks[5].collapsed);
        assert!(!s.playlist_tracks[2].collapsed);
    }

    // tests/Folders190jfTests.inc: folders190jf_normalize_and_nest
    #[test]
    fn folders190jf_normalize_and_nest() {
        let mut s = folder_song(&[0, 3, 1, 4]); // jumps: 1 can be at most 1 deep, 3 at most 2
        assert!(normalize_folders(&mut s));
        assert_eq!(depths_of(&s), vec![0, 1, 1, 2]);
        s.playlist_tracks[0].grouped = true; // (the first track is never grouped)
        assert_eq!(folder_depth(&s, 0), 0);

        let mut n = folder_song(&[0, 1, 1, 2, 0]);
        assert!(nest_track(&mut n, 2)); // 2 (with its child 3) under 1
        assert_eq!(depths_of(&n), vec![0, 1, 2, 3, 0]);
        assert!(!nest_track(&mut n, 2)); // already one under the track above
        assert!(!nest_track(&mut n, 0));
        // out of its folder: 2 (and 3) go below folder 1, one level up
        let mut u = folder_song(&[0, 1, 2, 2, 0]);
        assert!(unnest_track(&mut u, 2));
        assert_eq!(names_of(&u), "0,1,3,2,4,");
        assert_eq!(depths_of(&u), vec![0, 1, 2, 1, 0]);
        assert!(!unnest_track(&mut u, 4));
    }

    // tests/Folders190jfTests.inc: folders190jf_clone_keeps_level
    #[test]
    fn folders190jf_clone_keeps_level() {
        let mut s = folder_song(&[0, 1, 2, 0]);
        let mut c = Clip::default();
        c.track = 2;
        c.length = PPQ;
        s.playlist.push(c);
        let at = clone_track(&mut s, 2);
        assert_eq!(at, 3);
        assert_eq!(folder_depth(&s, 3), 2);
        assert_eq!(folder_parent(&s, 3), 1);
    }
}

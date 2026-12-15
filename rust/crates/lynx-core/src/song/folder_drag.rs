//! Round 190jf (slice B17): Alt+drag on a Playlist track header moves the track with its folder.
//! Where it lands decides its folder; dragging right goes one level deeper per step. Port of
//! `core/FolderDrag.h`.

use super::noteedit;
use super::song::Song;

pub const STEP_PX: i32 = 24; // a level per 24 px to the right of where the drag started

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drop {
    pub before: i32, // the old index the track will start at (move_folder's `before`); -1 = nowhere
    pub depth: i32,
}

// `row_under`: the row under the mouse (count = below the last row); `lower_half`: the mouse in
// that row's lower half; `dx`: the mouse's x minus the x where the drag started. `count`: the rows
// shown.
pub fn drop_at(song: &Song, track: i32, row_under: i32, lower_half: bool, dx: i32, count: i32) -> Drop {
    if track < 0 || track >= count {
        return Drop::default();
    }
    let end = noteedit::folder_end(song, track);
    let mut before = if lower_half { row_under + 1 } else { row_under }.clamp(0, count);
    // a collapsed folder's thin rows are one place: dropping on them lands after the folder
    if before < count && noteedit::is_folded_away(song, before) {
        let mut p = noteedit::folder_parent(song, before);
        while p >= 0 {
            if (p as usize) < song.playlist_tracks.len() && song.playlist_tracks[p as usize].collapsed {
                before = before.max(noteedit::folder_end(song, p) + 1);
            }
            p = noteedit::folder_parent(song, p);
        }
    }
    if before > track && before <= end + 1 {
        before = track; // (inside itself: it stays where it is)
    }
    // the folder it joins: the row below the place, when that row is in a folder (dropped among its tracks)
    let mut below = before;
    while below >= track && below <= end {
        // (skip the moving block itself)
        below += 1;
    }
    // (left in place, the track keeps its level and only the sideways drag changes it)
    let base = if before == track {
        noteedit::folder_depth(song, track)
    } else if below < count {
        noteedit::folder_depth(song, below)
    } else {
        0
    };
    let steps = dx / STEP_PX;
    let depth = (base + steps).clamp(0, noteedit::max_folder_depth_at(song, before, track));
    Drop { before, depth }
}

// Whether the drop changes anything (place or depth).
pub fn changes(song: &Song, track: i32, drop: Drop) -> bool {
    drop.before >= 0 && (drop.before != track || drop.depth != noteedit::folder_depth(song, track))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::playlist::PlaylistTrack;

    // the tests' folder song: d[t] = the track's level (0 = outside a folder)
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

    // folders190jf_alt_drag_drop_place
    #[test]
    fn alt_drag_drop_place() {
        //                        0  1  2  3  4
        let s = folder_song(&[0, 1, 1, 0, 0]);
        // track 4 dropped on the upper half of row 2 (inside the group): joins it, level 1
        assert_eq!(drop_at(&s, 4, 2, false, 0, 5), Drop { before: 2, depth: 1 });
        // on the lower half of row 2 (after the group's last track): stays outside; dragged right: joins at level 1
        assert_eq!(drop_at(&s, 4, 2, true, 0, 5), Drop { before: 3, depth: 0 });
        assert_eq!(drop_at(&s, 4, 2, true, STEP_PX, 5), Drop { before: 3, depth: 1 });
        assert_eq!(drop_at(&s, 4, 2, true, 5 * STEP_PX, 5), Drop { before: 3, depth: 2 }); // (clamped: under 2)
        // a member dragged left in place: out of the group
        assert_eq!(drop_at(&s, 2, 2, false, -STEP_PX, 5), Drop { before: 2, depth: 0 });
        // pressed and released in place: nothing changes
        assert!(!changes(&s, 2, drop_at(&s, 2, 2, false, 0, 5)));
        // the header dropped inside its own folder: stays
        assert_eq!(drop_at(&s, 0, 1, true, 0, 5), Drop { before: 0, depth: 0 });
        // over a collapsed folder's thin rows: lands after the folder
        let mut c = s;
        c.playlist_tracks[0].collapsed = true;
        assert_eq!(drop_at(&c, 4, 1, false, 0, 5), Drop { before: 3, depth: 0 });
    }
}

//! Port of `src/core/FolderDrag.h` (Alt+drag on a Playlist track header) and the `moveFolder` edit of
//! `src/core/NoteEdit.cpp` it lands in. Tests from `tests/Folders190jfTests.inc`.

use lynx_core::song::noteedit::{folder_depth, folder_end, folder_parent, is_folded_away, normalize_folders};
use lynx_core::song::Song;

/// A level per 24 px to the right of where the drag started.
pub const STEP_PX: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drop {
    /// The old index the track will start at (`move_folder`'s `before`); -1 = nowhere (no move).
    pub before: i32,
    pub depth: i32,
}

impl Default for Drop {
    fn default() -> Self {
        Self { before: -1, depth: 0 }
    }
}

/// The deepest `move_folder` allows there: one deeper than the track above the place (the moving
/// folder skipped, as it is taken out first).
pub fn max_folder_depth_at(song: &Song, before: i32, track: i32) -> i32 {
    let end = folder_end(song, track);
    for t in (0..before).rev() {
        if t >= track && t <= end {
            continue;
        }
        return folder_depth(song, t) + 1;
    }
    0
}

/// `row_under`: the row under the mouse (count = below the last row); `lower_half`: the mouse in
/// that row's lower half; `dx`: the mouse's x minus the x where the drag started. `count`: the rows
/// shown.
pub fn drop_at(song: &Song, track: i32, row_under: i32, lower_half: bool, dx: i32, count: i32) -> Drop {
    if track < 0 || track >= count {
        return Drop::default();
    }
    let end = folder_end(song, track);
    let mut before = if lower_half { row_under + 1 } else { row_under }.clamp(0, count);
    // a collapsed folder's thin rows are one place: dropping on them lands after the folder
    if before < count && is_folded_away(song, before) {
        let mut p = folder_parent(song, before);
        while p >= 0 {
            if (p as usize) < song.playlist_tracks.len() && song.playlist_tracks[p as usize].collapsed {
                before = before.max(folder_end(song, p) + 1);
            }
            p = folder_parent(song, p);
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
        folder_depth(song, track)
    } else if below < count {
        folder_depth(song, below)
    } else {
        0
    };
    let steps = dx / STEP_PX;
    let depth = (base + steps).clamp(0, max_folder_depth_at(song, before, track));
    Drop { before, depth }
}

/// Whether the drop changes anything (place or depth).
pub fn changes(song: &Song, track: i32, drop: &Drop) -> bool {
    drop.before >= 0 && (drop.before != track || drop.depth != folder_depth(song, track))
}

pub(crate) fn set_depth(song: &mut Song, track: i32, mut depth: i32) {
    if track <= 0 && depth > 0 {
        depth = 0; // (the first track is never grouped)
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    let t = &mut song.playlist_tracks[track as usize];
    t.grouped = depth > 0;
    t.nest = (depth - 1).max(0);
}

fn reorder_tracks(song: &mut Song, order: &[i32]) {
    let n = order.len() as i32;
    let mut new_index = vec![-1i32; n as usize];
    for (i, &o) in order.iter().enumerate() {
        new_index[o as usize] = i as i32;
    }
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.track >= 0 && c.track < n {
                c.track = new_index[c.track as usize];
            }
        }
    });
    let moved: Vec<_> = order.iter().map(|&o| song.playlist_tracks[o as usize].clone()).collect();
    song.playlist_tracks = moved;
}

/// Moves `track` with its folder so that it starts at the old index `before` (count = to the end),
/// at folder `depth` (clamped to what the place allows). The clips follow. Returns the track's new
/// index, -1 when nothing moved.
pub fn move_folder(song: &mut Song, track: i32, before: i32, depth: i32) -> i32 {
    let count = song.playlist_tracks.len() as i32;
    if track < 0 || track >= count {
        return -1;
    }
    let end = folder_end(song, track);
    let mut before = before.clamp(0, count);
    let n = count;
    if before > track && before <= end + 1 {
        before = track; // (dropped inside itself: the place stays, only the depth changes)
    }
    let depth = depth.clamp(0, max_folder_depth_at(song, before, track));

    let block: Vec<i32> = (track..=end).collect();
    let mut order = Vec::with_capacity(n as usize);
    for t in 0..n {
        if t == before {
            order.extend_from_slice(&block);
        }
        if t < track || t > end {
            order.push(t);
        }
    }
    if before >= n {
        order.extend_from_slice(&block);
    }

    let shift = depth - folder_depth(song, track);
    let depths: Vec<i32> = block.iter().map(|&t| folder_depth(song, t) + shift).collect();
    reorder_tracks(song, &order);
    let at = order.iter().position(|&t| t == track).unwrap() as i32;
    for (i, d) in depths.iter().enumerate() {
        set_depth(song, at + i as i32, (*d).max(0));
    }
    normalize_folders(song);
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::playlist::PlaylistTrack;
    use lynx_core::song::Clip;

    /// Tracks named "0".."n-1" with depths `d` (0 = not grouped).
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

    // tests/Folders190jfTests.inc: folders190jf_alt_drag_drop_place
    #[test]
    fn folders190jf_alt_drag_drop_place() {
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
        assert!(!changes(&s, 2, &drop_at(&s, 2, 2, false, 0, 5)));
        // the header dropped inside its own folder: stays
        assert_eq!(drop_at(&s, 0, 1, true, 0, 5), Drop { before: 0, depth: 0 });
        // over a collapsed folder's thin rows: lands after the folder
        let mut c = s;
        c.playlist_tracks[0].collapsed = true;
        assert_eq!(drop_at(&c, 4, 1, false, 0, 5), Drop { before: 3, depth: 0 });
    }

    // tests/Folders190jfTests.inc: folders190jf_move_folder_keeps_clips
    #[test]
    fn folders190jf_move_folder_keeps_clips() {
        let mut s = folder_song(&[0, 1, 1, 0, 0]);
        for t in 0..5 {
            let mut c = Clip::default();
            c.track = t;
            c.start = t as i64 * PPQ;
            c.length = PPQ;
            s.playlist.push(c);
        }
        // the folder 0..2 to the end, out of any group
        assert_eq!(move_folder(&mut s, 0, 5, 0), 2);
        assert_eq!(names_of(&s), "3,4,0,1,2,");
        assert_eq!(depths_of(&s), vec![0, 0, 0, 1, 1]);
        for c in s.playlist.iter() {
            // each clip on its old track's new row
            assert_eq!(s.playlist_tracks[c.track as usize].name, (c.start / PPQ).to_string());
        }
        // track 4 ("4", row 1) into the folder, between 0 and 1, level 1
        assert_eq!(move_folder(&mut s, 1, 3, 1), 2);
        assert_eq!(names_of(&s), "3,0,4,1,2,");
        assert_eq!(depths_of(&s), vec![0, 0, 1, 1, 1]);
        // the depth is clamped to what the place allows (at most one under the track above)
        assert_eq!(move_folder(&mut s, 0, 0, 5), 0);
        assert_eq!(folder_depth(&s, 0), 0);
        // dropped inside itself: the place stays, the level changes
        let mut t = folder_song(&[0, 1, 1, 1]);
        assert_eq!(move_folder(&mut t, 2, 3, 2), 2);
        assert_eq!(depths_of(&t), vec![0, 1, 2, 1]);
        assert_eq!(move_folder(&mut t, 9, 0, 0), -1);
    }
}

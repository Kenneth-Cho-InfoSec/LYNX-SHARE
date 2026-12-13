//! Slice of `src/ui/ClipGridComponent.cpp`: the drag descriptions between the grid, the Playlist and
//! the Detail View, whether a drag still holds the clip it started with, and the rectangle/track
//! selection shapes. The grid itself stays host glue.

use lynx_core::song::song::Song;

/// What a pick on the grid tells the Detail View.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridPick {
    Select,
    OpenClip,
    OpenTrack,
}

pub const GRID_DRAG_TAG: &str = "lynx-grid-clip";
pub const PLAYLIST_DRAG_TAG: &str = "lynx-playlist-clip";

/// A grid clip's drag description: `lynx-grid-clip|track|scene[|uid-hex]`.
pub fn grid_drag_description(track: i32, scene: i32, uid: u64) -> String {
    if uid != 0 {
        format!("{GRID_DRAG_TAG}|{track}|{scene}|{uid:x}")
    } else {
        format!("{GRID_DRAG_TAG}|{track}|{scene}")
    }
}

/// Parses a grid drag description into (track, scene, uid); uid 0 = none carried.
pub fn parse_grid_drag(description: &str) -> Option<(i32, i32, u64)> {
    let parts: Vec<&str> = description.split('|').collect();
    if parts.first() != Some(&GRID_DRAG_TAG) || !(parts.len() == 3 || parts.len() == 4) {
        return None;
    }
    let track = parts[1].parse::<i32>().ok()?;
    let scene = parts[2].parse::<i32>().ok()?;
    if track < 0 || scene < 0 {
        return None;
    }
    let uid = if parts.len() == 4 { u64::from_str_radix(parts[3], 16).ok()? } else { 0 };
    Some((track, scene, uid))
}

/// The grid clip at (track, scene) in the song's session grid, if any.
pub fn session_clip(song: &Song, track: i32, scene: i32) -> Option<&lynx_core::song::clip::Clip> {
    song.clip_grid.as_ref()?.clips.iter().find(|c| c.track == track && c.grid_slot == scene as i16)
}

/// The slot still holds the clip that was dragged out of it (by uid; a description without a uid
/// holds; a song replaced meanwhile — undo, a session guest — does not).
pub fn grid_drag_holds(song: &Song, description: &str) -> bool {
    let Some((track, scene, uid)) = parse_grid_drag(description) else { return false };
    if uid == 0 {
        return true;
    }
    session_clip(song, track, scene).is_some_and(|c| c.uid == uid)
}

/// A Playlist clip's drag description: `lynx-playlist-clip|index[|uid-hex]`.
pub fn playlist_drag_description(index: i32, uid: u64) -> String {
    if uid != 0 {
        format!("{PLAYLIST_DRAG_TAG}|{index}|{uid:x}")
    } else {
        format!("{PLAYLIST_DRAG_TAG}|{index}")
    }
}

/// Parses a Playlist clip drag description (index, uid); uid 0 = none carried.
pub fn parse_playlist_drag(description: &str) -> Option<(i32, u64)> {
    let parts: Vec<&str> = description.split('|').collect();
    if parts.first() != Some(&PLAYLIST_DRAG_TAG) || parts.len() < 2 {
        return None;
    }
    let index = parts[1].parse::<i32>().ok()?;
    if index < 0 {
        return None;
    }
    let uid = if parts.len() >= 3 { u64::from_str_radix(parts[2], 16).unwrap_or(0) } else { 0 };
    Some((index, uid))
}

/// The Playlist clip at the description's index is still the one dragged (by uid; true without one,
/// false when the index is out of range).
pub fn playlist_drag_holds(song: &Song, description: &str) -> bool {
    let Some((index, uid)) = parse_playlist_drag(description) else { return false };
    let Some(clip) = song.playlist.get(index as usize) else { return false };
    uid == 0 || clip.uid == uid
}

/// A rectangle selection's normalized corners (t0 <= t1, s0 <= s1).
pub fn rect_corners(t0: i32, s0: i32, t1: i32, s1: i32) -> (i32, i32, i32, i32) {
    (t0.min(t1), s0.min(s1), t0.max(t1), s0.max(s1))
}

/// How many slots a rectangle selects.
pub fn rect_slot_count(t0: i32, s0: i32, t1: i32, s1: i32) -> i32 {
    let (a, b, c, d) = rect_corners(t0, s0, t1, s1);
    (c - a + 1).max(0) * (d - b + 1).max(0)
}

/// The tracks selected together (Shift/Ctrl+click on the titles): the set, or just the selected
/// track when fewer than two are in it.
pub fn selected_tracks(track_set: &[i32], selected: i32) -> Vec<i32> {
    if track_set.len() < 2 {
        vec![selected]
    } else {
        let mut v: Vec<i32> = track_set.to_vec();
        v.sort_unstable();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;

    fn song_with(uid: u64) -> Song {
        let mut song = Song::default();
        let mut grid = lynx_core::song::project::ClipGrid::default();
        grid.clips.push(Clip { track: 2, grid_slot: 1, uid, ..Clip::default() });
        song.clip_grid = Some(grid);
        song.playlist.edit().push(Clip { uid: 77, ..Clip::default() });
        song
    }

    #[test]
    fn drag_descriptions_round_trip() {
        assert_eq!(grid_drag_description(2, 1, 0), "lynx-grid-clip|2|1");
        assert_eq!(parse_grid_drag("lynx-grid-clip|2|1|ff"), Some((2, 1, 255)));
        assert_eq!(parse_grid_drag("lynx-grid-clip|-1|1"), None);
        assert_eq!(parse_grid_drag("lynx-grid-clip|2"), None);
        assert_eq!(parse_grid_drag("other|2|1"), None);
        assert_eq!(parse_playlist_drag(&playlist_drag_description(3, 0xabc)), Some((3, 0xabc)));
        assert_eq!(parse_playlist_drag("lynx-playlist-clip|3"), Some((3, 0)));
    }

    #[test]
    fn drag_holds_by_uid() {
        let song = song_with(42);
        assert!(grid_drag_holds(&song, &grid_drag_description(2, 1, 42)));
        assert!(!grid_drag_holds(&song, &grid_drag_description(2, 1, 43)), "replaced under the drag");
        assert!(grid_drag_holds(&song, &grid_drag_description(2, 1, 0)), "no uid carried: holds");
        assert!(!grid_drag_holds(&song, "garbage"));
        assert!(!grid_drag_holds(&song, &grid_drag_description(9, 1, 42)), "no clip there now");
        assert!(playlist_drag_holds(&song, &playlist_drag_description(0, 77)));
        assert!(!playlist_drag_holds(&song, &playlist_drag_description(0, 78)));
        assert!(!playlist_drag_holds(&song, &playlist_drag_description(5, 0)));
    }

    #[test]
    fn rectangle_and_track_selection() {
        assert_eq!(rect_corners(3, 5, 1, 2), (1, 2, 3, 5));
        assert_eq!(rect_slot_count(3, 5, 1, 2), 12);
        assert_eq!(rect_slot_count(1, 1, 1, 1), 1);
        assert_eq!(selected_tracks(&[4], 4), vec![4]);
        assert_eq!(selected_tracks(&[5, 2, 5], 5), vec![2, 5]);
        assert_eq!(selected_tracks(&[], 0), vec![0]);
    }
}

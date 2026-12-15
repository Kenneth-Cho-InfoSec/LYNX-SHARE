//! Pinned Playlist tracks (REAPER's "Pin tracks to top", LYNX extra, round 190so): a pinned track
//! is drawn in a band at the top of the track area that does not scroll vertically; the other
//! tracks scroll under it. Nothing that plays changes, and an export leaves it out (a view).
//! The band holds the pinned tracks in their own order (with the automation lanes drawn under
//! them, when clip lanes are on), at most 40 % of the view's height. A pinned group header takes
//! its grouped tracks along (the menu pins them all). Port of `src/core/PinnedTracks.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::noteedit;
use super::playlistviewoptions::cliplanes::Projection;
use super::song::Song;

// Settings › LYNX extras "Pinned tracks": on = the menu item shows and pinned tracks stay at the
// top; off = every track scrolls as in FL (the pins stay in the project). On by default.
static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn is_pinned(song: &Song, track: i32) -> bool {
    track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].pinned
}

pub fn pinned_count(song: &Song) -> i32 {
    song.playlist_tracks.iter().filter(|t| t.pinned).count() as i32
}

// The tracks "Pin to top" / "Unpin" changes for a press on `track`: the track, and when it is a
// group header (FL's groups, LYNX's folders) every track of its group.
pub fn pin_targets(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if track < 0 {
        return out;
    }
    out.push(track);
    if !noteedit::is_group_header(song, track) {
        return out;
    }
    let depth = noteedit::folder_depth(song, track);
    for t in track + 1..song.playlist_tracks.len() as i32 {
        if !song.playlist_tracks[t as usize].grouped || noteedit::folder_depth(song, t) <= depth {
            break;
        }
        out.push(t);
    }
    out
}

// Moves the rows of pinned tracks (a pinned track and the lanes drawn under it) to the front of
// the drawn order, keeping the order inside each part. Returns how many rows are pinned (the
// band's rows: 0..order.size()).
pub fn pin_first(song: &Song, p: &mut Projection) -> i32 {
    if !enabled() {
        return 0;
    }
    let rows = p.order.len();
    let root_pinned = |p: &Projection, track: i32| {
        let owner = p.owner_of(track);
        is_pinned(song, if owner >= 0 { owner } else { track })
    };
    if !(0..rows).any(|r| root_pinned(p, p.order[r])) {
        return 0;
    }
    // Stable partition: `sort_by_key` on a bool key is stable, so each part keeps its order.
    let order = p.order.clone();
    let mut indices: Vec<usize> = (0..rows).collect();
    indices.sort_by_key(|&i| !root_pinned(p, order[i]));
    p.order = indices.iter().map(|&i| order[i]).collect();
    let mut count = 0;
    for r in 0..rows {
        let t = p.order[r];
        if t >= 0 && (t as usize) < p.row_of.len() {
            p.row_of[t as usize] = r as i32;
        }
        if root_pinned(p, t) {
            count = r as i32 + 1;
        }
    }
    count
}

// The band's height: the pinned rows' total, at most 40 % of the view (beyond that the band
// scrolls inside, the wheel over it).
pub fn band_height(pinned_rows_total: i32, view_height: i32) -> i32 {
    let most = (view_height * 2 / 5).max(0);
    pinned_rows_total.clamp(0, most)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::playlist::PlaylistTrack;
    use crate::song::playlistviewoptions::cliplanes;

    fn song_with_tracks(count: usize) -> Song {
        let mut song = Song::default();
        song.playlist_tracks.resize(count, PlaylistTrack::default());
        song
    }

    // playlistview190so_pinned_rows_come_first_in_their_own_order
    #[test]
    fn pinned_rows_come_first() {
        let was = enabled();
        set_enabled(true);
        let mut song = song_with_tracks(8);
        let mut p = cliplanes::project(&song, 8, false);
        assert_eq!(pin_first(&song, &mut p), 0); // nothing pinned: the order stays
        for t in 0..8 {
            assert_eq!(p.track_at(t), t);
        }
        song.playlist_tracks[5].pinned = true;
        song.playlist_tracks[2].pinned = true;
        p = cliplanes::project(&song, 8, false);
        assert_eq!(pin_first(&song, &mut p), 2);
        assert_eq!((p.track_at(0), p.track_at(1), p.track_at(2), p.track_at(3), p.track_at(4), p.track_at(7)), (2, 5, 0, 1, 3, 7));
        for t in 0..8 {
            // (rowOf follows the new order)
            assert_eq!(p.track_at(p.row(t)), t);
        }
        assert_eq!(pinned_count(&song), 2);
        assert!(is_pinned(&song, 2) && !is_pinned(&song, -1) && !is_pinned(&song, 99));
        // The extra switched off: the pins stay in the song, the rows are FL's order.
        set_enabled(false);
        p = cliplanes::project(&song, 8, false);
        assert_eq!(pin_first(&song, &mut p), 0);
        assert_eq!(p.track_at(0), 0);
        set_enabled(was);
    }

    // playlistview190so_a_pinned_track_takes_its_automation_lanes_and_a_group_header_its_tracks
    #[test]
    fn pinned_track_takes_its_lanes_and_group() {
        let was = enabled();
        set_enabled(true);
        // Track 4 is a lane under pinned track 1.
        let mut song = song_with_tracks(6);
        song.playlist_tracks[1].pinned = true;
        let mut p = Projection {
            order: vec![0, 1, 4, 2, 3, 5],
            row_of: vec![0, 1, 3, 4, 2, 5],
            owner: vec![-1, -1, -1, -1, 1, -1],
            children: vec![0, 1, 0, 0, 0, 0],
        };
        assert_eq!(pin_first(&song, &mut p), 2);
        assert_eq!((p.track_at(0), p.track_at(1), p.track_at(2)), (1, 4, 0)); // its lane right under it, inside the band

        // A group: header 2, grouped 3 and 4; 5 ungrouped.
        let mut grouped = song_with_tracks(6);
        grouped.playlist_tracks[3].grouped = true;
        grouped.playlist_tracks[4].grouped = true;
        assert_eq!(pin_targets(&grouped, 2), vec![2, 3, 4]);
        assert_eq!(pin_targets(&grouped, 3), vec![3]); // a member alone
        assert_eq!(pin_targets(&grouped, 5), vec![5]);
        assert!(pin_targets(&grouped, -1).is_empty());
        set_enabled(was);
    }

    // playlistview190so_the_band_never_takes_the_whole_view
    #[test]
    fn band_never_takes_the_whole_view() {
        assert_eq!(band_height(60, 600), 60);
        assert_eq!(band_height(900, 600), 240); // 40 % at most: the band scrolls inside beyond that
        assert_eq!(band_height(0, 600), 0);
        assert!(band_height(100, 30) <= 12);
        assert_eq!(band_height(-5, 600), 0);
    }
}

//! Picker panel entries dragged onto the Playlist. Port of `src/core/PickerDrop.h`
//! (issue #177, round 190hm): where FL Studio 2026 places them.
//!
//! A plain drop goes down one track per entry, a Shift drop chains them on
//! one track. Audio and automation clips dropped on an instrument track ask
//! once, and the answer either moves them to the next empty tracks or stops.

use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::song::Song;

pub const MAX_TRACKS: i32 = 500; // FL's Playlist tracks

/// The entries a drag takes: the picker's selection (selection order) when
/// the pressed entry is in it, else that entry.
pub fn dragged_entries(selection: &[i32], pressed: i32) -> Vec<i32> {
    if pressed < 0 {
        return Vec::new();
    }
    if !selection.contains(&pressed) {
        return vec![pressed];
    }
    selection.to_vec()
}

pub fn mode_of(song: &Song, track: i32) -> PlaylistTrackMode {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[track as usize].mode
    } else {
        PlaylistTrackMode::Unassigned
    }
}

/// FL FUN_00e3a710 (flags 1): the first track from `from` down that is
/// unassigned and holds no clip; -1 when none.
pub fn next_empty_track(song: &Song, from: i32) -> i32 {
    for t in from.max(0)..MAX_TRACKS {
        if mode_of(song, t) != PlaylistTrackMode::Unassigned {
            continue;
        }
        if !song.playlist.vec().iter().any(|c| c.track == t) {
            return t;
        }
    }
    -1
}

/// Whether FL's "Can't drop on an instrument track" question comes up for
/// this drop (asked once, before anything moves). `clips`: the dragged entries
/// as plain clips (kind, source, length), in drag order.
pub fn asks_about_instrument_track(song: &Song, clips: &[Clip], track: i32, chain: bool) -> bool {
    if clips.is_empty() || track < 0 {
        return false;
    }
    if chain {
        return clips[0].kind != ClipKind::Pattern && mode_of(song, track) == PlaylistTrackMode::Instrument;
    }
    for (k, c) in clips.iter().enumerate() {
        if track + k as i32 >= MAX_TRACKS {
            break;
        }
        if mode_of(song, track + k as i32) == PlaylistTrackMode::Instrument && c.kind != ClipKind::Pattern {
            return true;
        }
    }
    false
}

/// The clips the drop places (their track and start set), in drag order.
/// `start`: the snapped time; `chain`: Shift held; `move_off`: the answer to
/// the instrument-track question (true = Yes; ignored when there was no question).
pub fn place(song: &Song, clips: &[Clip], track: i32, start: i64, chain: bool, move_off: bool) -> Vec<Clip> {
    let mut out = Vec::new();
    if track < 0 || track >= MAX_TRACKS {
        return out;
    }
    let start = start.max(0);
    let mut track = track;

    if chain {
        if let Some(first) = clips.first() {
            if first.kind != ClipKind::Pattern && mode_of(song, track) == PlaylistTrackMode::Instrument {
                if !move_off {
                    return out;
                }
                track = next_empty_track(song, track);
                if track < 0 {
                    return out;
                }
            }
        }
        let mut at = start;
        for c in clips {
            let mut c = c.clone();
            c.track = track;
            c.start = at;
            at += c.length.max(1);
            out.push(c);
        }
        return out;
    }

    let mut shift = 0; // tracks gained by moving off instrument tracks
    for (k, c) in clips.iter().enumerate() {
        let mut t = track + k as i32 + shift;
        if t >= MAX_TRACKS {
            continue;
        }
        let mut c = c.clone();
        let mode = mode_of(song, t);
        if mode == PlaylistTrackMode::Instrument && c.kind != ClipKind::Pattern {
            if !move_off {
                break;
            }
            // (the clips this drop already placed count as used tracks)
            let mut probe = song.clone();
            probe.playlist.edit().extend(out.iter().cloned());
            let empty = next_empty_track(&probe, t);
            if empty < 0 {
                break;
            }
            shift += empty - t;
            t = empty;
        } else if mode == PlaylistTrackMode::Audio && c.kind != ClipKind::Audio {
            continue;
        }
        c.track = t;
        c.start = start;
        out.push(c);
    }
    out
}

/// The current pattern after a drop: the last dropped pattern (plain drop),
/// unchanged with Shift or with no pattern.
pub fn current_pattern_after(placed: &[Clip], chain: bool, current: i32) -> i32 {
    if chain {
        return current;
    }
    for c in placed.iter().rev() {
        if c.kind == ClipKind::Pattern {
            return c.pattern;
        }
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::playlist::PlaylistTrack;

    fn clip(kind: ClipKind, index: i32, length: i64) -> Clip {
        Clip {
            kind,
            pattern: if kind == ClipKind::Pattern { index } else { 0 },
            channel: if kind == ClipKind::Audio { index } else { -1 },
            automation: if kind == ClipKind::Automation { index } else { -1 },
            length,
            ..Default::default()
        }
    }

    // tracks 0..7; track 3 an audio track, track 5 an instrument track
    fn song() -> Song {
        let mut s = Song::default();
        s.playlist_tracks = vec![PlaylistTrack::default(); 8];
        s.playlist_tracks[3].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[5].mode = PlaylistTrackMode::Instrument;
        s
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_dragged_entries_follow_the_picker_selection
    #[test]
    fn dragged_entries_follow_the_picker_selection() {
        assert_eq!(dragged_entries(&[1, 4], 2), vec![2]);
        assert_eq!(dragged_entries(&[4, 1, 6], 1), vec![4, 1, 6]);
        assert_eq!(dragged_entries(&[], 0), vec![0]);
        assert!(dragged_entries(&[1], -1).is_empty());
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_plain_drop_goes_down_one_track_per_entry
    #[test]
    fn plain_drop_goes_down_one_track_per_entry() {
        let s = song();
        let patterns = [clip(ClipKind::Pattern, 0, 384), clip(ClipKind::Pattern, 2, 768)];
        assert!(!asks_about_instrument_track(&s, &patterns, 0, false));
        let placed = place(&s, &patterns, 0, 1536, false, false);
        assert_eq!(placed.len(), 2);
        assert_eq!((placed[0].track, placed[0].start, placed[0].pattern, placed[0].length), (0, 1536, 0, 384));
        assert_eq!((placed[1].track, placed[1].start, placed[1].pattern, placed[1].length), (1, 1536, 2, 768));
        assert_eq!(place(&s, &patterns, 0, -50, false, false)[0].start, 0);
        assert_eq!(current_pattern_after(&placed, false, 7), 2);
        assert_eq!(current_pattern_after(&placed, true, 7), 7);
        assert_eq!(current_pattern_after(&[clip(ClipKind::Audio, 3, 96)], false, 7), 7);
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_audio_track_takes_only_audio_clips
    #[test]
    fn audio_track_takes_only_audio_clips() {
        let s = song();
        let patterns = [clip(ClipKind::Pattern, 0, 384), clip(ClipKind::Pattern, 1, 384), clip(ClipKind::Pattern, 2, 384)];
        let placed = place(&s, &patterns, 2, 0, false, false);
        assert_eq!(placed.len(), 2);
        assert_eq!((placed[0].track, placed[0].pattern), (2, 0));
        assert_eq!((placed[1].track, placed[1].pattern), (4, 2));
        let audio = place(&s, &[clip(ClipKind::Audio, 9, 192)], 3, 96, false, false);
        assert_eq!(audio.len(), 1);
        assert_eq!((audio[0].track, audio[0].channel, audio[0].start), (3, 9, 96));
        assert!(!asks_about_instrument_track(&s, &[clip(ClipKind::Pattern, 0, 384)], 5, false));
        assert_eq!(place(&s, &[clip(ClipKind::Pattern, 0, 384)], 5, 0, false, false)[0].track, 5);
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_instrument_track_question
    #[test]
    fn instrument_track_question() {
        let mut s = song();
        let mut used = Clip::default();
        used.track = 6; // track 6 holds a clip, so the next empty track after 5 is 7
        s.playlist.push(used);
        let audio = [clip(ClipKind::Audio, 1, 96), clip(ClipKind::Audio, 2, 96), clip(ClipKind::Audio, 3, 96)];
        assert!(asks_about_instrument_track(&s, &audio, 4, false));
        assert!(!asks_about_instrument_track(&s, &audio, 6, false));
        let no = place(&s, &audio, 4, 0, false, false);
        assert_eq!(no.len(), 1);
        assert_eq!(no[0].track, 4);
        let yes = place(&s, &audio, 4, 0, false, true);
        assert_eq!(yes.len(), 3);
        assert_eq!((yes[0].track, yes[1].track, yes[2].track), (4, 7, 8));
        assert!(asks_about_instrument_track(&s, &[clip(ClipKind::Automation, 0, 1536)], 5, false));
        assert_eq!(next_empty_track(&s, 3), 4);
        assert_eq!(next_empty_track(&s, 5), 7);
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_shift_drop_chains_on_one_track
    #[test]
    fn shift_drop_chains_on_one_track() {
        let s = song();
        let patterns = [clip(ClipKind::Pattern, 0, 384), clip(ClipKind::Pattern, 1, 1536), clip(ClipKind::Pattern, 2, 96)];
        let placed = place(&s, &patterns, 1, 768, true, false);
        assert_eq!(placed.len(), 3);
        assert_eq!((placed[0].track, placed[0].start), (1, 768));
        assert_eq!((placed[1].track, placed[1].start), (1, 768 + 384));
        assert_eq!((placed[2].track, placed[2].start), (1, 768 + 384 + 1536));
        assert_eq!(place(&s, &patterns, 3, 0, true, false).len(), 3);
        let audio = [clip(ClipKind::Audio, 1, 96), clip(ClipKind::Audio, 2, 192)];
        assert!(asks_about_instrument_track(&s, &audio, 5, true));
        assert!(place(&s, &audio, 5, 0, true, false).is_empty());
        let yes = place(&s, &audio, 5, 0, true, true);
        assert_eq!(yes.len(), 2);
        assert_eq!((yes[0].track, yes[1].track, yes[1].start), (6, 6, 96));
    }

    // tests/PickerDrop190hmTests.inc: pickerdrop190hm_track_limit
    #[test]
    fn track_limit() {
        let s = song();
        let placed = place(&s, &[clip(ClipKind::Pattern, 0, 96), clip(ClipKind::Pattern, 1, 96)], 499, 0, false, false);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].track, 499);
        assert!(place(&s, &[clip(ClipKind::Pattern, 0, 96)], 500, 0, false, false).is_empty());
    }
}

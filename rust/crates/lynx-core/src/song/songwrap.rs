//! Where Song mode's transport goes back to the start. Port of `core/SongWrap.h`.
//!
//! `Song::song_length()` is the end of the last clip; with nothing arranged it is the current pattern's
//! length. A wrap is a jump, and a jump ends every voice, so nothing wraps while nothing is
//! arranged: the position runs on.

use super::patternblocks;
use super::project::PlayMode;
use super::song::Song;
use super::video::videotrack;

// Something is arranged: a clip in the Playlist, a Pattern Block or a video clip.
pub fn arranged(song: &Song) -> bool {
    !song.playlist.is_empty() || patternblocks::end(song) > 0 || videotrack::video_end(&song.video_tracks) > 0.0
}

// Where Song mode's transport wraps: song_length(), or 0 (no wrap) while nothing is arranged.
pub fn wrap_length(song: &Song) -> i64 {
    if arranged(song) { song.song_length() } else { 0 }
}

// The Clip-launch layout plays on past the arranged song's end (Live's Arrangement with Loop off), so a
// launched clip is never cut by the song's wrap. The loop region still loops, and FL's Performance mode
// keeps its loop back to the Start marker.
pub fn plays_on_past_end(song: &Song, clip_launch_layout: bool) -> bool {
    clip_launch_layout && song.mode == PlayMode::Song && !song.loop_plays() && !song.performance_mode
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::Clip;

    #[test]
    fn nothing_wraps_while_nothing_is_arranged() {
        let mut s = Song::default();
        assert!(!arranged(&s));
        assert_eq!(wrap_length(&s), 0);
        s.playlist.push(Clip { length: 3 * 960, ..Default::default() });
        assert!(arranged(&s));
        assert_eq!(wrap_length(&s), 3 * 960);
        // the Clip-launch layout plays on past the end unless the loop plays or Performance mode is on
        s.mode = PlayMode::Song;
        assert!(plays_on_past_end(&s, true));
        assert!(!plays_on_past_end(&s, false));
        s.loop_start = 0;
        s.loop_end = 100;
        assert!(!plays_on_past_end(&s, true));
        s.loop_off = true;
        assert!(plays_on_past_end(&s, true));
        s.performance_mode = true;
        assert!(!plays_on_past_end(&s, true));
    }
}

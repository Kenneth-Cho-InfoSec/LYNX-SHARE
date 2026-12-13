//! Follow's pause: pause auto-follow on manual edit/scroll, resume on play/stop.
//! Port of `src/core/FollowPause.h`.

pub const VIEW_COUNT: usize = 4;
pub const PLAYLIST: usize = 0;
pub const PIANO_ROLL: usize = 1;
pub const CHANNEL_RACK: usize = 2;
pub const AUDIO_EDITOR: usize = 3;

#[derive(Clone, Debug)]
pub struct State {
    pub paused: [bool; VIEW_COUNT],
    pub last_playing: bool,
    pub layout_changed_ms: f64,
}

pub const LAYOUT_GRACE_MS: f64 = 750.0;

impl Default for State {
    fn default() -> Self {
        Self {
            paused: [false; VIEW_COUNT],
            last_playing: false,
            layout_changed_ms: -1.0e12,
        }
    }
}

impl State {
    /// An edit by hand (or a scroll seen outside a layout switch).
    /// `pausing` = the layout/option pauses Follow, `following` = Follow is on.
    pub fn pause(&mut self, view: usize, pausing: bool, following: bool) {
        if pausing && following && view < VIEW_COUNT {
            self.paused[view] = true;
        }
    }

    /// A sideways scroll a view saw between two frames, `now_ms` on any steady clock.
    pub fn pause_for_scroll(&mut self, view: usize, pausing: bool, following: bool, now_ms: f64) {
        if now_ms - self.layout_changed_ms >= LAYOUT_GRACE_MS {
            self.pause(view, pausing, following);
        }
    }

    pub fn is_paused(&self, view: usize, pausing: bool) -> bool {
        pausing && view < VIEW_COUNT && self.paused[view]
    }

    pub fn follows(&self, view: usize, following: bool, pausing: bool) -> bool {
        following && !self.is_paused(view, pausing)
    }

    pub fn resume(&mut self, view: usize) {
        if view < VIEW_COUNT {
            self.paused[view] = false;
        }
    }

    /// Each view's frame step tells the transport's state: play or stop lifts every pause.
    pub fn note_transport(&mut self, playing: bool) {
        if playing != self.last_playing {
            self.paused = [false; VIEW_COUNT];
        }
        self.last_playing = playing;
    }

    pub fn layout_changed(&mut self, now_ms: f64) {
        self.paused = [false; VIEW_COUNT];
        self.layout_changed_ms = now_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qa190kp_pause_counts_only_where_pausing_is_on() {
        let mut s = State::default();
        s.note_transport(true);
        // Clip-launch layout (pausing): a scroll by hand pauses the Playlist's Follow
        s.pause_for_scroll(PLAYLIST, true, true, 10000.0);
        assert!(s.is_paused(PLAYLIST, true));
        assert!(!s.follows(PLAYLIST, true, true));
        // the same pause, read in the Pattern / Simple layout (not pausing): Follow goes on
        assert!(!s.is_paused(PLAYLIST, false));
        assert!(s.follows(PLAYLIST, true, false));
        // nothing pauses where pausing is off, nor a view whose Follow is off
        let mut t = State::default();
        t.pause(PIANO_ROLL, false, true);
        t.pause(PIANO_ROLL, true, false);
        assert!(!t.paused[PIANO_ROLL]);
    }

    #[test]
    fn qa190kp_layout_switch_lifts_pauses_and_its_scrolls_pause_nothing() {
        let mut s = State::default();
        s.note_transport(true);
        s.pause(PLAYLIST, true, true);
        s.pause(PIANO_ROLL, true, true);
        s.layout_changed(5000.0);
        assert!(!s.paused[PLAYLIST] && !s.paused[PIANO_ROLL]);
        // the new layout's sizes move the views right after the switch: no pause
        s.pause_for_scroll(PLAYLIST, true, true, 5000.0 + LAYOUT_GRACE_MS - 1.0);
        assert!(!s.is_paused(PLAYLIST, true));
        // a scroll by hand later still pauses
        s.pause_for_scroll(PLAYLIST, true, true, 5000.0 + LAYOUT_GRACE_MS + 1.0);
        assert!(s.is_paused(PLAYLIST, true));
    }

    #[test]
    fn qa190kp_play_or_stop_lifts_pauses_and_a_click_resumes() {
        let mut s = State::default();
        s.note_transport(true);
        s.pause(AUDIO_EDITOR, true, true);
        s.note_transport(true); // still playing: kept
        assert!(s.is_paused(AUDIO_EDITOR, true));
        s.note_transport(false); // a stop lifts it
        assert!(!s.is_paused(AUDIO_EDITOR, true));
        s.pause(CHANNEL_RACK, true, true);
        s.resume(CHANNEL_RACK);
        assert!(!s.is_paused(CHANNEL_RACK, true));
        s.resume(99); // out of range: ignored
        s.pause(99, true, true);
        assert!(!s.is_paused(99, true));
    }
}

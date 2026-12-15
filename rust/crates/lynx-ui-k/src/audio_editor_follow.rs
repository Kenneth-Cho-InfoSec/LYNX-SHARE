//! The launched clip's playhead in the audio editor: where it lands in the file, when the view follows it, and
//! when a hand scroll or an edit pauses Follow.
//!
//! Port of `launchedFrame` (its plain, unwarped branch), `followLaunched` and `watchFollowPause` in
//! `src/ui/AudioEditor.cpp`. The clip grid lookup, the transport clocks and the host's Follow registry stay with
//! the host; `follows_now` is passed in.

use lynx_core::song::meter::PPQ;

/// `launchedFrame` without the warp axis: the launched clip's position folded into its length, its offset added,
/// converted from ticks at the song tempo to a file frame (truncated, clamped to the file). `None` for a clip of
/// no positive length.
pub fn launched_frame(clock_now: f64, advance_ticks: f64, anchor: f64, clip_length: i64, clip_offset: i64, bpm: f64, sample_rate: f64, frames: i64) -> Option<i64> {
    if clip_length <= 0 {
        return None;
    }
    let into = (clock_now + advance_ticks - anchor).max(0.0) % clip_length as f64;
    let tick = clip_offset as f64 + into;
    let frame = tick / PPQ as f64 * 60.0 / bpm.max(1.0) * sample_rate;
    Some((frame as i64).clamp(0, frames))
}

/// `followLaunched`: Follow is on for this view and the head (in view units) has left the visible span, at a zoom
/// past the whole-file fit.
pub fn follow_launched(follows_now: bool, head_unit: f64, view_start: f64, width: i32, fpp: f64, max_fpp: f64) -> bool {
    follows_now && (head_unit > view_start + width as f64 * fpp || head_unit < view_start) && fpp < max_fpp
}

/// `watchFollowPause`'s memory: the view and history position seen on the last tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FollowWatch {
    pub view_start: f64,
    pub fpp: f64,
    /// `(history size, history position)`.
    pub edits: (i32, i32),
    pub known: bool,
}

impl FollowWatch {
    /// One timer tick: `true` when Follow must pause — while the editor plays or a launched head shows, a scroll
    /// by hand (the view moved at the same zoom) or an edit (the history moved) since the last tick. The current
    /// view/history is remembered either way.
    pub fn watch(&mut self, playing_or_launched: bool, view_start: f64, fpp: f64, edits: (i32, i32)) -> bool {
        let pause = playing_or_launched
            && self.known
            && ((view_start != self.view_start && fpp == self.fpp) || edits != self.edits);
        self.view_start = view_start;
        self.fpp = fpp;
        self.edits = edits;
        self.known = true;
        pause
    }

    /// Follow itself moved the view (`stepLaunchedHead`): remember it so the move is not read as a hand scroll.
    pub fn note_follow_view(&mut self, view_start: f64) {
        self.view_start = view_start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launched_frame_follows_the_clip_loop() {
        // 4 beats long (3840 ticks), offset 480, at 120 BPM / 1000 Hz: a beat is 500 frames
        // clock 0 + advance 960 - anchor 960 = 0 -> into the clip at its offset: 0.5 beat = 250 frames
        assert_eq!(launched_frame(0.0, 960.0, 960.0, 3840, 480, 120.0, 1000.0, 100_000), Some(250));
        // 2 beats into the loop: (480 + 1920) ticks = 1250 frames
        assert_eq!(launched_frame(1920.0, 960.0, 960.0, 3840, 480, 120.0, 1000.0, 100_000), Some(1250));
        // past the loop length wraps
        assert_eq!(launched_frame(3840.0, 960.0, 960.0, 3840, 480, 120.0, 1000.0, 100_000), Some(250));
        // before the anchor clamps to the clip start
        assert_eq!(launched_frame(0.0, 0.0, 960.0, 3840, 480, 120.0, 1000.0, 100_000), Some(250));
        // clamped to the file, truncated like the C++ cast
        assert_eq!(launched_frame(1920.0, 960.0, 960.0, 3840, 480, 120.0, 1000.0, 1000), Some(1000));
        // no clip
        assert_eq!(launched_frame(0.0, 0.0, 0.0, 0, 0, 120.0, 1000.0, 1000), None);
        assert_eq!(launched_frame(0.0, 0.0, 0.0, -5, 0, 120.0, 1000.0, 1000), None);
    }

    #[test]
    fn follow_needs_the_head_outside_and_zoom_past_fit() {
        // view [0, 1000) frames at fpp 10 over 100 px; max fpp 100
        assert!(follow_launched(true, 1500.0, 0.0, 100, 10.0, 100.0));
        assert!(follow_launched(true, -1.0, 0.0, 100, 10.0, 100.0));
        assert!(!follow_launched(true, 500.0, 0.0, 100, 10.0, 100.0), "inside the view");
        assert!(!follow_launched(true, 1000.0, 0.0, 100, 10.0, 100.0), "at the right edge: still in");
        assert!(!follow_launched(false, 1500.0, 0.0, 100, 10.0, 100.0), "Follow off");
        assert!(!follow_launched(true, 5000.0, 0.0, 100, 100.0, 100.0), "zoomed to fit: nothing to page");
    }

    #[test]
    fn a_hand_scroll_or_edit_pauses_follow_but_follow_itself_does_not() {
        let mut w = FollowWatch::default();
        // first tick only learns the state
        assert!(!w.watch(true, 0.0, 2.0, (1, 0)));
        // steady playback: no pause
        assert!(!w.watch(true, 0.0, 2.0, (1, 0)));
        // Follow pages the view and notes it: no pause
        w.note_follow_view(500.0);
        assert!(!w.watch(true, 500.0, 2.0, (1, 0)));
        // a hand scroll at the same zoom: pause
        assert!(w.watch(true, 700.0, 2.0, (1, 0)));
        // remembered now: steady again
        assert!(!w.watch(true, 700.0, 2.0, (1, 0)));
        // a zoom change is not a scroll: no pause
        assert!(!w.watch(true, 700.0, 4.0, (1, 0)));
        // an edit (history moved) while playing: pause
        assert!(w.watch(true, 700.0, 4.0, (2, 1)));
        // nothing playing or launched: never pauses
        assert!(!w.watch(false, 900.0, 4.0, (3, 2)));
    }
}

//! Transport and editing helpers. Port of `src/core/TransportEdit.h`: partial quantize, the Piano Roll's playhead
//! in Song mode, the ruler's seek target, the editors' Follow (paged, continuous and inside a loop), and where Stop
//! sends the playhead. Pure logic; the JUCE handlers are host glue.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::clip::{pattern_tick_in_clip, Clip, ClipKind};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::Song;

/// `tick` moved `strength` (0..1) of the way to the nearest multiple of `grid`; never below 0.
pub fn quantize_tick(tick: i64, grid: i64, strength: f64) -> i64 {
    let grid = grid.max(1);
    let strength = strength.clamp(0.0, 1.0);
    let target = (tick + grid / 2) / grid * grid;
    let moved = tick + ((target - tick) as f64 * strength).round() as i64;
    moved.max(0)
}

/// Moves the starts of the notes `indices` toward the grid (lengths kept).
pub fn quantize_note_starts(pattern: &mut Pattern, indices: &[i32], grid: i64, strength: f64) {
    let len = pattern.notes.size();
    for &i in indices {
        if i >= 0 && (i as usize) < len {
            let n = &mut pattern.notes.edit()[i as usize];
            n.start = quantize_tick(n.start, grid, strength);
        }
    }
}

/// Moves the starts of the clips `indices` toward the grid (lengths and contents kept).
pub fn quantize_clip_starts(clips: &mut [Clip], indices: &[i32], grid: i64, strength: f64) {
    for &i in indices {
        if i >= 0 && (i as usize) < clips.len() {
            let c = &mut clips[i as usize];
            c.start = quantize_tick(c.start, grid, strength);
        }
    }
}

/// Where the Piano Roll's playhead is inside `pattern` (ticks of the pattern), or -1 when that pattern is not
/// playing. `linear_origin` >= 0: a Loop-record-off take in Pattern mode plays once from there.
pub fn pattern_playhead(song: &Song, pattern: i32, transport_tick: f64, linear_origin: f64) -> f64 {
    if pattern < 0 || pattern as usize >= song.patterns.len() || transport_tick < 0.0 {
        return -1.0;
    }
    let p = &song.patterns[pattern as usize];
    if song.mode == PlayMode::Pattern {
        if pattern != song.current_pattern {
            return -1.0;
        }
        if linear_origin >= 0.0 && transport_tick >= linear_origin {
            return transport_tick - linear_origin;
        }
        let length = p.effective_length(song.meter()).max(1) as f64;
        return transport_tick % length;
    }

    let in_song = transport_tick % song.song_length().max(1) as f64;
    let mut best: Option<&Clip> = None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern
            && c.pattern == pattern
            && in_song >= c.start as f64
            && in_song < c.end() as f64
            && best.is_none_or(|b| c.track < b.track)
        {
            best = Some(c);
        }
    }
    match best {
        Some(c) => pattern_tick_in_clip(c, in_song, p.effective_length(song.meter())),
        None => -1.0,
    }
}

/// Where the transport goes when the Piano Roll's ruler is clicked at `pattern_tick`: in Pattern mode that
/// position; in Song mode the same place in the playing clip of `pattern`, else in its earliest one. -1 when
/// the pattern has no clip.
pub fn pattern_seek_target(song: &Song, pattern: i32, pattern_tick: f64, transport_tick: f64) -> f64 {
    let pattern_tick = pattern_tick.max(0.0);
    if song.mode == PlayMode::Pattern {
        return pattern_tick;
    }
    let in_song = if transport_tick >= 0.0 { transport_tick % song.song_length().max(1) as f64 } else { -1.0 };
    let mut playing: Option<&Clip> = None;
    let mut earliest: Option<&Clip> = None;
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern || c.pattern != pattern {
            continue;
        }
        if in_song >= c.start as f64 && in_song < c.end() as f64 && playing.is_none_or(|p| c.track < p.track) {
            playing = Some(c);
        }
        if earliest.is_none_or(|e| c.start < e.start || (c.start == e.start && c.track < e.track)) {
            earliest = Some(c);
        }
    }
    let Some(clip) = playing.or(earliest) else { return -1.0 };
    let in_clip = (pattern_tick - clip.offset as f64).clamp(0.0, (clip.length - 1).max(0) as f64);
    clip.start as f64 + in_clip
}

/// Follow: when the playhead leaves the view, the view jumps a page so the playhead is `lead_ticks` from its
/// left edge. Returns the new view start (unchanged while the playhead is in view).
pub fn follow_view_start(view_start: f64, view_ticks: f64, tick: f64, lead_ticks: f64, right_margin_ticks: f64) -> f64 {
    if tick < 0.0 || view_ticks <= 0.0 {
        return view_start;
    }
    if tick < view_start || tick > view_start + view_ticks - right_margin_ticks {
        return (tick - lead_ticks).max(0.0);
    }
    view_start
}

/// Follow, continuously: the playhead stays `lead_ticks` from the view's left edge, rounded to whole pixels.
pub fn follow_view_start_continuous(tick: f64, lead_ticks: f64, pixels_per_tick: f64) -> f64 {
    if tick < 0.0 {
        return 0.0;
    }
    let raw = (tick - lead_ticks).max(0.0);
    if pixels_per_tick > 0.0 { (raw * pixels_per_tick).round() / pixels_per_tick } else { raw }
}

/// Follow inside a loop of `loop_ticks` (the Piano Roll in Pattern mode). `loop_ticks` <= 0: the plain rule.
pub fn follow_view_start_in_loop(view_start: f64, view_ticks: f64, tick: f64, lead_ticks: f64, right_margin_ticks: f64, loop_ticks: f64) -> f64 {
    if loop_ticks <= 0.0 || tick < 0.0 || view_ticks <= 0.0 {
        return follow_view_start(view_start, view_ticks, tick, lead_ticks, right_margin_ticks);
    }
    let end_in_view = loop_ticks <= view_start + view_ticks;
    if tick >= view_start && tick <= view_start + view_ticks - if end_in_view { 0.0 } else { right_margin_ticks } {
        return view_start;
    }
    if tick < view_start && tick < view_ticks - right_margin_ticks {
        return 0.0;
    }
    (tick - lead_ticks).max(0.0).min(loop_ticks - view_ticks)
}

/// Where Stop sends the playhead: the remembered seek position, else the start; already stopped, always the start.
pub fn stop_target(already_stopped: bool, remember_seek: bool, seek_mark: i64) -> i64 {
    if already_stopped {
        return 0;
    }
    if remember_seek && seek_mark > 0 { seek_mark } else { 0 }
}

/// Where Stop or Space (while playing) sends the playhead (FL 2026's seek mark rule).
pub fn stop_return_target(already_stopped: bool, remember_seek: bool, space_key: bool, mark: i64, play_start: i64) -> i64 {
    if already_stopped {
        return 0;
    }
    if remember_seek {
        (if mark >= 0 { mark } else { play_start }).max(0)
    } else if space_key {
        play_start.max(0)
    } else {
        0
    }
}

/// Shift+Space while playing: the start of the time selection (Song mode), else of the song / pattern.
pub fn shift_space_stop_target(song_mode: bool, has_time_selection: bool, selection_start: i64) -> i64 {
    if song_mode && has_time_selection { selection_start.max(0) } else { 0 }
}

/// Right-click on the Piano roll's play button.
pub fn roll_play_right_click_target(playing: bool, position: f64, last_start: f64) -> f64 {
    if playing || position != last_start { last_start.max(0.0) } else { 0.0 }
}

static W_TO_START: AtomicBool = AtomicBool::new(false);

/// LYNX extra (off by default): REAPER's W goes to the start.
pub fn w_goes_to_start() -> bool {
    W_TO_START.load(Ordering::Relaxed)
}
pub fn set_w_goes_to_start(on: bool) {
    W_TO_START.store(on, Ordering::Relaxed);
}

/// The extra's W and nothing that comes first takes it.
pub fn w_key_goes_to_start(extra_on: bool, key_code: i32, any_modifier: bool, typing_keyboard_takes_it: bool, text_field_focused: bool) -> bool {
    extra_on && (key_code == 'W' as i32 || key_code == 'w' as i32) && !any_modifier && !typing_keyboard_takes_it && !text_field_focused
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::meter::{Meter, PPQ};
    use lynx_core::song::note::Note;

    // tests/Transport162Tests.inc
    #[test]
    fn quantize_tick_strength() {
        assert_eq!((quantize_tick(130, 240, 1.0), quantize_tick(110, 240, 1.0), quantize_tick(120, 240, 1.0)), (240, 0, 240));
        assert_eq!(quantize_tick(100, 240, 0.5), 50);
        assert_eq!(quantize_tick(200, 240, 0.5), 220);
        assert_eq!(quantize_tick(480, 240, 0.5), 480);
        assert!(quantize_tick(101, 240, 0.5) == 50 || quantize_tick(101, 240, 0.5) == 51);
        let mut t = 300;
        for _ in 0..12 {
            t = quantize_tick(t, 240, 0.5);
        }
        assert_eq!(t, 240);
        assert_eq!((quantize_tick(130, 240, 0.0), quantize_tick(0, 240, 0.5), quantize_tick(7, 0, 1.0)), (130, 0, 7));
        assert_eq!((quantize_tick(100, 240, 3.0), quantize_tick(100, 240, -1.0)), (0, 100));
    }

    #[test]
    fn quantize_notes_and_clips() {
        let mut p = Pattern::default();
        for s in [10, 250, 470] {
            p.notes.push(Note { start: s, length: 77, ..Note::default() });
        }
        quantize_note_starts(&mut p, &[0, 1, 2, 9], 240, 0.5);
        assert_eq!((p.notes[0].start, p.notes[1].start, p.notes[2].start), (5, 245, 475));
        assert_eq!((p.notes[0].length, p.notes[2].length), (77, 77));
        let mut q = p.clone();
        quantize_note_starts(&mut q, &[0, 1, 2], 240, 1.0);
        for i in 0..3 {
            let n = q.notes.get(i).unwrap();
            let nearest = (n.start + 120) / 240 * 240;
            assert_eq!(n.start, nearest);
        }

        let mut clips = vec![Clip::default(); 2];
        clips[0].start = 3840 + 500;
        clips[0].length = 1000;
        clips[0].offset = 96;
        clips[1].start = 100;
        quantize_clip_starts(&mut clips, &[0], 3840, 1.0);
        assert_eq!((clips[0].start, clips[0].length, clips[0].offset, clips[1].start), (3840, 1000, 96, 100));
        quantize_clip_starts(&mut clips, &[1], 960, 0.5);
        assert_eq!(clips[1].start, 50);
    }

    #[test]
    fn piano_roll_playhead() {
        let mut song = Song::make_default();
        song.beats_per_bar = 4;
        song.patterns.resize(2, Pattern::default());
        let bar = PPQ * 4;
        song.patterns[0].notes.push(Note { start: 0, length: bar, ..Note::default() });
        song.current_pattern = 0;

        song.mode = PlayMode::Pattern;
        let len = song.patterns[0].effective_length(Meter::new(4, 4)) as f64;
        assert!((pattern_playhead(&song, 0, len + 100.0, -1.0) - 100.0).abs() < 1e-9);
        assert!(pattern_playhead(&song, 1, 100.0, -1.0) < 0.0);
        // Loop record off: the take runs on past the pattern end
        assert!((pattern_playhead(&song, 0, len + 100.0, 0.0) - (len + 100.0)).abs() < 1e-9);
        assert!((pattern_playhead(&song, 0, len * 3.0 + 5.0, len as f64) - (2.0 * len + 5.0)).abs() < 1e-9);
        assert!((pattern_playhead(&song, 0, 10.0, len as f64) - 10.0).abs() < 1e-9);

        song.mode = PlayMode::Song;
        let mut c = Clip::default();
        c.kind = ClipKind::Pattern;
        c.pattern = 0;
        c.track = 2;
        c.start = 2 * bar;
        c.length = bar;
        c.offset = 240;
        song.playlist.push(c.clone());
        let mut other = c.clone();
        other.pattern = 1;
        other.start = 0;
        song.playlist.push(other);
        assert!((pattern_playhead(&song, 0, (2 * bar + 10) as f64, -1.0) - 250.0).abs() < 1e-9);
        assert!(pattern_playhead(&song, 0, (bar + 10) as f64, -1.0) < 0.0);
        assert!((pattern_playhead(&song, 1, 10.0, -1.0) - 250.0).abs() < 1e-9);
        let mut upper = c.clone();
        upper.track = 0;
        upper.offset = 0;
        song.playlist.push(upper);
        assert!((pattern_playhead(&song, 0, (2 * bar + 10) as f64, -1.0) - 10.0).abs() < 1e-9);
        assert!((pattern_playhead(&song, 0, (song.song_length() + 2 * bar + 10) as f64, -1.0) - 10.0).abs() < 1e-9);
        assert!(pattern_playhead(&song, 7, 10.0, -1.0) < 0.0 && pattern_playhead(&song, 0, -1.0, -1.0) < 0.0);

        // tests/Rack170aTests.inc: the rack's playhead uses the Piano Roll's rule
        let mut rack = Song::make_default();
        rack.patterns.resize(2, Pattern::default());
        rack.current_pattern = 1;
        rack.mode = PlayMode::Song;
        let mut rc = Clip::default();
        rc.kind = ClipKind::Pattern;
        rc.pattern = 1;
        rc.start = 4 * PPQ;
        rc.length = 4 * PPQ;
        rack.playlist.push(rc);
        assert_eq!(pattern_playhead(&rack, 1, (5 * PPQ) as f64, -1.0), PPQ as f64);
        assert!(pattern_playhead(&rack, 1, PPQ as f64, -1.0) < 0.0);
        assert!(pattern_playhead(&rack, 0, (5 * PPQ) as f64, -1.0) < 0.0);

        // tests/MixPre167qTests.inc: a 1-bar pattern in an 8-beat clip wraps with the passes
        let mut stretched = Song::make_default();
        stretched.playlist.clear();
        stretched.patterns.resize(1, Pattern::default());
        stretched.patterns[0].notes.push(Note { start: 0, length: 4 * PPQ, ..Note::default() });
        stretched.mode = PlayMode::Song;
        let mut sc = Clip::default();
        sc.kind = ClipKind::Pattern;
        sc.pattern = 0;
        sc.start = 0;
        sc.length = 8 * PPQ;
        stretched.playlist.push(sc);
        assert_eq!(pattern_playhead(&stretched, 0, (5 * PPQ) as f64, -1.0), PPQ as f64);
        // a pattern as long as the clip plays once: the playhead stays where it is
        stretched.patterns[0].length_ticks = 8 * PPQ;
        assert_eq!(pattern_playhead(&stretched, 0, (5 * PPQ) as f64, -1.0), (5 * PPQ) as f64);
    }

    #[test]
    fn piano_roll_ruler_seek() {
        let mut song = Song::make_default();
        song.beats_per_bar = 4;
        song.patterns.resize(2, Pattern::default());
        let bar = PPQ * 4;
        song.mode = PlayMode::Pattern;
        assert_eq!(pattern_seek_target(&song, 0, 500.0, 0.0), 500.0);
        assert_eq!(pattern_seek_target(&song, 0, -5.0, 0.0), 0.0);

        song.mode = PlayMode::Song;
        assert!(pattern_seek_target(&song, 0, 500.0, 0.0) < 0.0);
        let mut a = Clip::default();
        a.kind = ClipKind::Pattern;
        a.pattern = 0;
        a.track = 1;
        a.start = 4 * bar;
        a.length = bar;
        a.offset = 100;
        let mut b = a.clone();
        b.start = 2 * bar;
        b.offset = 0;
        song.playlist.push(a);
        song.playlist.push(b);
        assert_eq!(pattern_seek_target(&song, 0, 500.0, 0.0), (2 * bar + 500) as f64);
        assert_eq!(pattern_seek_target(&song, 0, 500.0, (4 * bar + 10) as f64), (4 * bar + 400) as f64);
        assert_eq!(pattern_seek_target(&song, 0, 50.0, (4 * bar + 10) as f64), (4 * bar) as f64);
        assert_eq!(pattern_seek_target(&song, 0, (5 * bar) as f64, (4 * bar + 10) as f64), (5 * bar - 1) as f64);
        assert!(pattern_seek_target(&song, 1, 10.0, 0.0) < 0.0);
    }

    #[test]
    fn follow_and_stop() {
        assert_eq!(follow_view_start(1000.0, 4000.0, 2000.0, 100.0, 0.0), 1000.0);
        assert_eq!(follow_view_start(1000.0, 4000.0, 5200.0, 100.0, 0.0), 5100.0);
        assert_eq!(follow_view_start(1000.0, 4000.0, 4950.0, 100.0, 100.0), 4850.0);
        assert_eq!(follow_view_start(1000.0, 4000.0, 500.0, 100.0, 0.0), 400.0);
        assert_eq!(follow_view_start(1000.0, 4000.0, 50.0, 100.0, 0.0), 0.0);
        assert_eq!(follow_view_start(1000.0, 4000.0, -1.0, 100.0, 0.0), 1000.0);

        assert_eq!(follow_view_start_continuous(500.0, 1000.0, 2.0), 0.0);
        assert_eq!(follow_view_start_continuous(1500.0, 1000.0, 2.0), 500.0);
        assert_eq!(follow_view_start_continuous(3000.0, 1000.0, 2.0), 2000.0);
        assert_eq!(follow_view_start_continuous(-1.0, 1000.0, 2.0), 0.0);
        assert_eq!(follow_view_start_continuous(0.0, 1000.0, 2.0), 0.0);
        assert_eq!(follow_view_start_continuous(1500.3, 1000.0, 2.0), 500.5);
        assert_eq!(follow_view_start_continuous(1500.3, 1000.0, 1.0), 500.0);

        {
            let (lead, margin) = (20.0, 20.0);
            let mut tick = 0.0;
            while tick < 1536.0 {
                assert_eq!(follow_view_start_in_loop(0.0, 1536.0, tick, lead, margin, 1536.0), 0.0);
                tick += 0.5;
            }
            assert_ne!(follow_view_start(0.0, 1536.0, 1530.0, lead, margin), 0.0);
            assert_eq!(follow_view_start_in_loop(0.0, 4000.0, 1535.9, lead, margin, 1536.0), 0.0);
            assert_eq!(follow_view_start_in_loop(0.0, 4000.0, 0.0, lead, margin, 1536.0), 0.0);

            let mut view = 0.0;
            let mut starts = Vec::new();
            let (length, width) = (3000.0, 1300.0);
            for _lap in 0..2 {
                let mut tick = 0.0;
                while tick < length {
                    let next = follow_view_start_in_loop(view, width, tick, lead, margin, length);
                    if next != view {
                        starts.push(next);
                        view = next;
                    }
                    tick += 0.25;
                }
            }
            assert_eq!(starts.len(), 5);
            assert!(starts[0] > 0.0 && starts[0] < starts[1]);
            assert_eq!(starts[1], length - width);
            assert_eq!(starts[2], 0.0);
            assert_eq!(starts[3], starts[0]);
            assert_eq!(starts[4], starts[1]);
            for s in starts {
                assert!(s + width <= length);
            }
            assert_eq!(follow_view_start_in_loop(500.0, 1536.0, 3.0, lead, margin, 1536.0), 0.0);
            assert_eq!(
                follow_view_start_in_loop(1000.0, 4000.0, 4990.0, 100.0, 100.0, 0.0),
                follow_view_start(1000.0, 4000.0, 4990.0, 100.0, 100.0)
            );
            assert_eq!(follow_view_start_in_loop(1000.0, 4000.0, -1.0, 100.0, 100.0, 8000.0), 1000.0);
        }

        assert_eq!(stop_target(false, false, 5000), 0);
        assert_eq!(stop_target(false, true, 5000), 5000);
        assert_eq!(stop_target(false, true, -1), 0);
        assert_eq!(stop_target(true, true, 5000), 0);
        assert_eq!(stop_return_target(false, true, false, 5000, 100), 5000);
        assert_eq!(stop_return_target(false, true, true, -1, 100), 100);
        assert_eq!(stop_return_target(false, false, true, 5000, 100), 100);
        assert_eq!(stop_return_target(false, false, false, 5000, 100), 0);
        assert_eq!(stop_return_target(true, true, true, 5000, 100), 0);
        // tests/Bugs190gyTests.inc: issue169_stop_and_space_go_back_to_the_seek_mark
        assert_eq!(stop_return_target(false, true, true, 4 * 384, 0), 4 * 384);
        assert_eq!(stop_return_target(false, true, false, 4 * 384, 0), 4 * 384);
        assert_eq!(stop_return_target(false, true, false, -1, 1152), 1152);
        assert_eq!(stop_return_target(false, true, true, -1, 1152), 1152);
        assert_eq!(stop_return_target(true, true, false, 4 * 384, 1152), 0);
        assert_eq!(stop_return_target(false, false, true, 4 * 384, 1152), 1152);
        assert_eq!(stop_return_target(false, false, false, 4 * 384, 1152), 0);
        assert_eq!(stop_return_target(false, true, true, -1, -5), 0);
        assert_eq!(shift_space_stop_target(true, true, 700), 700);
        assert_eq!(shift_space_stop_target(true, false, 700), 0);
        assert_eq!(shift_space_stop_target(false, true, 700), 0);
        // tests/Issue11cTests.inc: issue11c_shift_space_stop_target_matches_fl
        assert_eq!(shift_space_stop_target(false, false, 0), 0);
        assert_eq!(shift_space_stop_target(true, true, -5), 0);

        assert_eq!(roll_play_right_click_target(true, 9000.0, 3000.0), 3000.0);
        assert_eq!(roll_play_right_click_target(false, 9000.0, 3000.0), 3000.0);
        assert_eq!(roll_play_right_click_target(false, 3000.0, 3000.0), 0.0);
    }

    #[test]
    fn w_extra() {
        let was = w_goes_to_start();
        assert!(!was); // off in a fresh profile
        set_w_goes_to_start(true);
        assert!(w_goes_to_start());
        assert!(w_key_goes_to_start(true, 'W' as i32, false, false, false));
        assert!(w_key_goes_to_start(true, 'w' as i32, false, false, false));
        assert!(!w_key_goes_to_start(true, 'W' as i32, true, false, false));
        assert!(!w_key_goes_to_start(true, 'W' as i32, false, true, false));
        assert!(!w_key_goes_to_start(true, 'W' as i32, false, false, true));
        assert!(!w_key_goes_to_start(false, 'W' as i32, false, false, false));
        assert!(!w_key_goes_to_start(true, 'Q' as i32, false, false, false));
        set_w_goes_to_start(was);
    }
}

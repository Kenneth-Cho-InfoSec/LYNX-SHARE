//! Port of the Playlist clip edits of `src/core/ClipOps.h` that are not already in `lynx-core`: the Shift / Alt +
//! arrow moves, the wheel nudge of a clip's content, the scroll that follows a moved clip and "Select by selected
//! source". `lynx-core`'s `clipops` already has `shift_clips_in_time`, `pixel_step_ticks` and `inverted_selection`;
//! they are reused, not copied. Tests from `tests/PlaylistKeys190agTests.inc`, `tests/Playlist189eTests.inc` and
//! `tests/Playlist189gTests.inc`.

use lynx_core::song::{ChannelDef, Clip, ClipKind, InstrumentKind, Song};

/// The last Playlist track (FL's 500 rows, 0-based).
pub const LAST_TRACK: i32 = 499;

/// Shift+Up / Down: the selected clips move by `tracks`, held so none leaves 0…499 and the selection keeps its shape.
/// Returns the shift applied.
pub fn shift_clips_track(playlist: &mut [Clip], selection: &[i32], mut tracks: i32) -> i32 {
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            let track = playlist[i as usize].track;
            tracks = tracks.clamp(-track, LAST_TRACK - track);
        }
    }
    for &i in selection {
        if i >= 0 && (i as usize) < playlist.len() {
            playlist[i as usize].track += tracks;
        }
    }
    tracks
}

/// Shift+wheel: the content of the chosen clips moves `delta` ticks (their offset grows; negative = later), held so
/// that no offset goes below 0. Returns the shift applied.
pub fn shift_clip_content(playlist: &mut [Clip], clips: &[i32], mut delta: i64) -> i64 {
    for &i in clips {
        if i >= 0 && (i as usize) < playlist.len() {
            delta = delta.max(-playlist[i as usize].offset);
        }
    }
    for &i in clips {
        if i >= 0 && (i as usize) < playlist.len() {
            playlist[i as usize].offset += delta;
        }
    }
    delta
}

/// The scroll that keeps the leading edge of a moved clip in view: `edge` is the clip's new tick, `view_pixels` the
/// Playlist's width, `pixels_per_tick` the zoom. Returns the new scroll (in ticks).
pub fn scroll_to_show_edge(scroll_ticks: f64, view_pixels: f64, pixels_per_tick: f64, edge: i64, moving_later: bool) -> f64 {
    if view_pixels <= 0.0 || pixels_per_tick <= 0.0 {
        return scroll_ticks;
    }
    let margin = (view_pixels / 32.0).round().max(1.0);
    let ticks_per_pixel = 1.0 / pixels_per_tick;
    if moving_later {
        if edge as f64 > scroll_ticks + (view_pixels - margin) * ticks_per_pixel {
            (edge as f64 - (view_pixels - 3.0 * margin) * ticks_per_pixel).max(0.0)
        } else {
            scroll_ticks
        }
    } else if (edge as f64) < scroll_ticks + margin * ticks_per_pixel {
        (edge as f64 - 3.0 * margin * ticks_per_pixel).max(0.0)
    } else {
        scroll_ticks
    }
}

fn sample_path(song: &Song, channel: i32) -> Option<&str> {
    let c: &ChannelDef = song.channels.get(channel as usize)?;
    if channel < 0 || c.instrument != InstrumentKind::AudioClip {
        return None;
    }
    Some(&c.sample_path)
}

/// Every clip of the current source: a pattern, an automation, or an audio clip (another channel of the same file
/// counts too).
pub fn clips_of_source(song: &Song, source: &Clip) -> Vec<i32> {
    let mut out = Vec::new();
    for i in 0..song.playlist.size() {
        let o = &song.playlist[i];
        if o.kind != source.kind {
            continue;
        }
        let same = match source.kind {
            ClipKind::Pattern => o.pattern == source.pattern,
            ClipKind::Automation => o.automation == source.automation,
            ClipKind::Audio => {
                let a = sample_path(song, o.channel);
                let b = sample_path(song, source.channel);
                o.channel == source.channel || (a.is_some() && b.is_some() && !a.unwrap().is_empty() && a == b)
            }
        };
        if same {
            out.push(i as i32);
        }
    }
    out
}

/// Whether a painted clip would overlap a clip of the same source on its track (FL: no copy there).
pub fn paint_would_stack(playlist: &[Clip], c: &Clip) -> bool {
    playlist.iter().any(|other| {
        if other.track != c.track || other.kind != c.kind || other.start >= c.end() || c.start >= other.end() {
            return false;
        }
        match c.kind {
            ClipKind::Pattern => other.pattern == c.pattern,
            ClipKind::Audio => other.channel == c.channel,
            ClipKind::Automation => other.automation == c.automation,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clipops;

    fn clip(pattern: i32, track: i32, start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Pattern, pattern, track, start, length, ..Default::default() }
    }

    fn audio_clip(channel: i32, track: i32, start: i64) -> Clip {
        Clip { kind: ClipKind::Audio, channel, track, start, length: 96, ..Default::default() }
    }

    #[test]
    fn selection_stops_together_at_the_song_start_and_keeps_its_spacing() {
        let mut clips = vec![clip(0, 0, 48, 96), clip(0, 1, 240, 96), clip(0, 2, 960, 96)];
        assert_eq!(clipops::shift_clips_in_time(&mut clips, &[0, 1], -24), -24);
        assert!(clips[0].start == 24 && clips[1].start == 216 && clips[2].start == 960);
        assert_eq!(clipops::shift_clips_in_time(&mut clips, &[0, 1], -96), -24);
        assert!(clips[0].start == 0 && clips[1].start == 192 && clips[1].start - clips[0].start == 192);
        assert_eq!(clipops::shift_clips_in_time(&mut clips, &[0, 1], -96), 0);
        assert!(clips[0].start == 0 && clips[1].start == 192);
        assert!(clips[0].length == 96 && clips[1].length == 96 && clips[0].offset == 0);
        assert_eq!(clipops::shift_clips_in_time(&mut clips, &[-1, 7, 2], 96), 96);
        assert!(clips[2].start == 1056);
    }

    #[test]
    fn selection_stops_together_at_the_first_and_last_track() {
        let mut clips = vec![clip(0, 0, 0, 96), clip(0, 2, 0, 96), clip(0, 498, 0, 96)];
        assert_eq!(shift_clips_track(&mut clips, &[0, 1], -1), 0);
        assert!(clips[0].track == 0 && clips[1].track == 2);
        assert_eq!(shift_clips_track(&mut clips, &[1], -1), -1);
        assert!(clips[1].track == 1);
        assert_eq!(shift_clips_track(&mut clips, &[1, 2], 1), 1);
        assert!(clips[1].track == 2 && clips[2].track == 499);
        assert_eq!(shift_clips_track(&mut clips, &[1, 2], 1), 0);
        assert!(clips[1].track == 2 && clips[2].track == 499);
        assert!(clips[0].start == 0 && clips[1].start == 0 && clips[2].start == 0);
    }

    #[test]
    fn moved_onto_occupied_space_clips_overlap_like_after_a_drag() {
        let mut clips = vec![clip(0, 0, 0, 192), clip(0, 1, 96, 192), clip(0, 0, 384, 96)];
        assert_eq!(shift_clips_track(&mut clips, &[1], -1), -1);
        assert!(clips.len() == 3 && clips[1].track == 0 && clips[1].start == 96 && clips[1].length == 192);
        assert!(clips[0].track == 0 && clips[0].start == 0 && clips[0].length == 192);
        assert_eq!(clipops::shift_clips_in_time(&mut clips, &[1], 288), 288);
        assert!(clips[1].start == 384 && clips[2].start == 384 && clips[2].length == 96);
    }

    #[test]
    fn fine_step_is_one_pixel_of_ticks_and_never_less_than_a_tick() {
        assert_eq!(clipops::pixel_step_ticks(0.125), 8);
        assert_eq!(clipops::pixel_step_ticks(0.4), 3);
        assert_eq!(clipops::pixel_step_ticks(1.0), 1);
        assert_eq!(clipops::pixel_step_ticks(12.0), 1);
        assert_eq!(clipops::pixel_step_ticks(0.0), 1);
    }

    #[test]
    fn view_follows_the_leading_edge_of_the_moved_clips() {
        let (view, zoom) = (640.0, 0.5);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 1600, true), 1000.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 1600, false), 1000.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 2241, true), 2241.0 - 1160.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 2240, true), 1000.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 1039, false), 1039.0 - 120.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 1040, false), 1000.0);
        assert_eq!(scroll_to_show_edge(100.0, view, zoom, 60, false), 0.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 500, true), 1000.0);
        assert_eq!(scroll_to_show_edge(1000.0, view, zoom, 5000, false), 1000.0);
        assert_eq!(scroll_to_show_edge(1000.0, 0.0, zoom, 5000, true), 1000.0);
    }

    #[test]
    fn wheel_nudge_shifts_the_content_not_the_clip() {
        let mut clips = vec![clip(0, 0, 384, 384), clip(0, 0, 768, 384), clip(0, 0, 0, 96)];
        clips[0].offset = 10;
        clips[1].offset = 50;
        assert_eq!(shift_clip_content(&mut clips, &[0, 1], 35), 35);
        assert!(clips[0].offset == 45 && clips[1].offset == 85 && clips[0].start == 384 && clips[1].start == 768 && clips[2].offset == 0);
        assert_eq!(shift_clip_content(&mut clips, &[0, 1], -100), -45);
        assert!(clips[0].offset == 0 && clips[1].offset == 40);
    }

    #[test]
    fn select_by_source_and_invert() {
        let mut song = Song::default();
        song.playlist.assign(vec![clip(0, 0, 0, 0), clip(1, 1, 0, 0), clip(0, 2, 96, 0)]);
        for path in ["C:/s/kick.wav", "C:/s/kick.wav", "C:/s/snare.wav"] {
            song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, sample_path: path.into(), ..Default::default() });
        }
        let a = song.channels.size() as i32 - 3;
        for k in 0..3 {
            song.playlist.push(audio_clip(a + k, 3, 200 * k as i64));
        }
        assert_eq!(clips_of_source(&song, &clip(0, 0, 0, 0)), vec![0, 2]);
        let mut source = Clip { kind: ClipKind::Audio, channel: a, ..Default::default() };
        assert_eq!(clips_of_source(&song, &source), vec![3, 4]);
        source.channel = a + 2;
        assert_eq!(clips_of_source(&song, &source), vec![5]);
        assert!(clips_of_source(&song, &clip(7, 0, 0, 0)).is_empty());
        assert_eq!(clipops::inverted_selection(6, &[1, 3, 9]), vec![0, 2, 4, 5]);
        assert!(clipops::inverted_selection(0, &[]).is_empty());
    }
}

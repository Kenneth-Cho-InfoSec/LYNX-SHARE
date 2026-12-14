//! The video lanes' layout and hit testing, and the export helpers around the video clips.
//! Port of the non-drawing logic of `src/ui/VideoTracks.cpp`: `VideoLanesView`'s
//! `contentHeight` / `laneHeight` / `laneTop` / `secondsAt` / `xOf` / `hitAt`, and
//! `videotracks::hasVideo` / `videoFileFor`. Paint, menus, drags and windows stay in the host.

use std::path::{Path, PathBuf};

use lynx_core::song::Song;

use lynx_core_j::tempo_map::TempoMap;

pub const TIMECODE_HEIGHT: i32 = 16;
pub const DEFAULT_LANE_HEIGHT: i32 = 60;
pub const DIVIDER_HEIGHT: i32 = 5;

// The section's natural height (0 without video tracks).
pub fn content_height(song: &Song) -> i32 {
    if song.video_tracks.is_empty() {
        return 0;
    }
    let mut h = DIVIDER_HEIGHT + if song.video.show_timecode_ruler { TIMECODE_HEIGHT } else { 0 };
    for t in &song.video_tracks {
        h += if t.height > 0 { t.height } else { DEFAULT_LANE_HEIGHT };
    }
    h
}

pub fn lane_height(song: &Song, track: i32) -> i32 {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return DEFAULT_LANE_HEIGHT;
    }
    let t = &song.video_tracks[track as usize];
    if t.height > 0 { t.height } else { DEFAULT_LANE_HEIGHT }
}

pub fn lane_top(song: &Song, track: i32) -> i32 {
    let mut y = if song.video.show_timecode_ruler { TIMECODE_HEIGHT } else { 0 };
    for i in 0..track {
        y += lane_height(song, i);
    }
    y
}

pub fn seconds_at<F: Fn(i32) -> f64>(map: &TempoMap, x_to_tick: F, x: i32) -> f64 {
    map.seconds(x_to_tick(x).max(0.0))
}

pub fn x_of<F: Fn(f64) -> i32>(map: &TempoMap, tick_to_x: F, song_seconds: f64) -> i32 {
    tick_to_x(map.ticks(song_seconds))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HitPart {
    #[default]
    None,
    Body,
    Head,
    Tail,
    Header,
    Mute,
    Divider,
    Timecode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hit {
    pub track: i32,
    pub clip: i32,
    pub part: HitPart,
}

// What is under `p`, with `tick_to_x` = the Playlist's tick → x (clips are in song time).
pub fn hit_at<F: Fn(f64) -> i32>(
    song: &Song,
    map: &TempoMap,
    tick_to_x: &F,
    header_width: i32,
    height: i32,
    p: (i32, i32),
) -> Hit {
    let mut h = Hit::default();
    let (x, y) = p;
    if y >= height - DIVIDER_HEIGHT {
        h.part = HitPart::Divider;
        return h;
    }
    if song.video.show_timecode_ruler && y < TIMECODE_HEIGHT {
        h.part = if x >= header_width { HitPart::Timecode } else { HitPart::None };
        return h;
    }
    for t in 0..song.video_tracks.len() as i32 {
        if y >= lane_top(song, t) && y < lane_top(song, t) + lane_height(song, t) {
            h.track = t;
            if x < header_width {
                h.part = if x < 18 { HitPart::Mute } else { HitPart::Header };
                return h;
            }
            let clips = &song.video_tracks[t as usize].clips;
            for c in (0..clips.len() as i32).rev() {
                let clip = &clips[c as usize];
                let x0 = x_of(map, tick_to_x, clip.start);
                let x1 = x_of(map, tick_to_x, clip.end());
                if x >= x0 - 1 && x <= x1 + 1 {
                    h.clip = c;
                    let edge = 6.min(2.max((x1 - x0) / 4));
                    h.part = if x <= x0 + edge {
                        HitPart::Head
                    } else if x >= x1 - edge {
                        HitPart::Tail
                    } else {
                        HitPart::Body
                    };
                    return h;
                }
            }
            h.part = HitPart::None;
            return h;
        }
    }
    h
}

// The first unmuted track's first clip (the one an export shows).
fn export_clip(song: &Song) -> Option<&lynx_core::song::VideoClip> {
    for t in &song.video_tracks {
        if !t.muted {
            if let Some(c) = t.clips.first() {
                return Some(c);
            }
        }
    }
    None
}

pub fn has_video(song: &Song) -> bool {
    export_clip(song).is_some()
}

// The file name of the video next to an exported audio file (the video's own container when
// stream copy keeps it).
pub fn video_file_for(song: &Song, audio: &Path) -> PathBuf {
    let mut ext = String::from("mp4");
    if let Some(c) = export_clip(song) {
        let source = Path::new(&c.path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(source.as_str(), "mov" | "mkv" | "m4v" | "mp4") {
            ext = source;
        }
    }
    let with_ext = audio.with_extension(&ext);
    if with_ext == audio {
        let stem = audio.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        audio.with_file_name(format!("{stem} (video).{ext}"))
    } else {
        with_ext
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::video::{VideoClip, VideoTrack};
    use lynx_core::song::Song;

    fn song_with(tracks: Vec<VideoTrack>) -> Song {
        let mut song = Song::make_default();
        song.video_tracks = tracks;
        song
    }

    fn clip(start: f64, length: f64, uid: u64) -> VideoClip {
        VideoClip { start, length, uid, ..Default::default() }
    }

    #[test]
    fn lanes_layout_and_content_height() {
        let mut song = song_with(Vec::new());
        assert_eq!(content_height(&song), 0);
        song.video_tracks = vec![
            VideoTrack { height: 40, ..Default::default() },
            VideoTrack { height: 0, ..Default::default() },
        ];
        // divider + timecode + 40 + the default lane
        assert_eq!(content_height(&song), DIVIDER_HEIGHT + TIMECODE_HEIGHT + 40 + DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_height(&song, 0), 40);
        assert_eq!(lane_height(&song, 1), DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_height(&song, 9), DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_top(&song, 0), TIMECODE_HEIGHT);
        assert_eq!(lane_top(&song, 1), TIMECODE_HEIGHT + 40);
        song.video.show_timecode_ruler = false;
        assert_eq!(lane_top(&song, 1), 40);
    }

    #[test]
    fn hit_testing_the_lanes() {
        let song = song_with(vec![VideoTrack { clips: vec![clip(10.0, 20.0, 1)], ..Default::default() }]);
        let map = TempoMap::new(&song, 1000.0);
        let tick_to_x = |t: f64| 100 + t as i32; // 1 px per tick, after the header
        let header = 100;
        let height = content_height(&song);
        // the divider at the bottom
        let h = hit_at(&song, &map, &tick_to_x, header, height, (200, height - 2));
        assert_eq!(h.part, HitPart::Divider);
        // the timecode row
        let h = hit_at(&song, &map, &tick_to_x, header, height, (200, 2));
        assert_eq!(h.part, HitPart::Timecode);
        let h = hit_at(&song, &map, &tick_to_x, header, height, (2, 2));
        assert_eq!(h.part, HitPart::None);
        // the header: mute LED, then the header
        let y = lane_top(&song, 0) + 10;
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, (5, y)).part, HitPart::Mute);
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, (50, y)).part, HitPart::Header);
        // the clip: head, body, tail (10…30 s)
        let x0 = x_of(&map, tick_to_x, 10.0);
        let x1 = x_of(&map, tick_to_x, 30.0);
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, (x0, y)), Hit { track: 0, clip: 0, part: HitPart::Head });
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, ((x0 + x1) / 2, y)).part, HitPart::Body);
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, (x1, y)).part, HitPart::Tail);
        assert_eq!(hit_at(&song, &map, &tick_to_x, header, height, (x1 + 10, y)).part, HitPart::None);
    }

    // VideoTracks.cpp: secondsAt(x) = map.seconds(max(0, playlist.xToTick(x))) and xOf(s).
    #[test]
    fn seconds_and_x_round_trip() {
        let song = song_with(vec![VideoTrack::default()]);
        let map = TempoMap::new(&song, 1000.0);
        let x_to_tick = |x: i32| x as f64;
        let tick_to_x = |t: f64| t.round() as i32;
        assert_eq!(seconds_at(&map, x_to_tick, 0), 0.0);
        // a pixel left of the ruler is clamped to 0 ticks
        assert_eq!(seconds_at(&map, x_to_tick, -50), 0.0);
        for s in [1.0, 12.5, 33.3] {
            let x = x_of(&map, tick_to_x, s);
            assert!((seconds_at(&map, x_to_tick, x) - s).abs() < 1e-6);
        }
    }

    #[test]
    fn the_export_clip() {
        // nothing to show
        assert!(export_clip(&song_with(Vec::new())).is_none());
        let a = VideoClip { path: "/a.mp4".into(), ..clip(0.0, 1.0, 1) };
        let b = VideoClip { path: "/b.mp4".into(), ..clip(2.0, 1.0, 2) };
        // a muted track and a track with no clips are skipped
        let song = song_with(vec![
            VideoTrack { muted: true, clips: vec![a.clone()], ..Default::default() },
            VideoTrack { clips: vec![], ..Default::default() },
            VideoTrack { clips: vec![b.clone(), a.clone()], ..Default::default() },
        ]);
        assert_eq!(export_clip(&song).map(|c| c.uid), Some(2));
        // all muted: no picture
        let song = song_with(vec![VideoTrack { muted: true, clips: vec![a], ..Default::default() }]);
        assert!(export_clip(&song).is_none());
    }

    #[test]
    fn export_helpers() {
        let mut song = song_with(vec![VideoTrack {
            clips: vec![VideoClip { path: "/a/b.MOV".into(), ..clip(0.0, 1.0, 1) }],
            ..Default::default()
        }]);
        assert!(has_video(&song));
        assert_eq!(video_file_for(&song, Path::new("/out/mix.wav")), PathBuf::from("/out/mix.mov"));
        assert_eq!(video_file_for(&song, Path::new("/out/mix.mov")), PathBuf::from("/out/mix (video).mov"));
        song.video_tracks[0].muted = true;
        assert!(!has_video(&song));
        assert_eq!(video_file_for(&song, Path::new("/out/mix.wav")), PathBuf::from("/out/mix.mp4"));
    }
}

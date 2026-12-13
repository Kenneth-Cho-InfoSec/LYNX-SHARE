//! Video tracks and the project's video settings. Port of `core/VideoTrack.h` / `.cpp`
//! (the parts that do not need the Song's tempo map).

use crate::videotime::{frame_start, Rate};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoClip {
    pub path: String,
    pub start: f64,
    pub offset: f64,
    pub length: f64,
    pub duration: f64,
    pub uid: u64,
}

impl VideoClip {
    pub fn end(&self) -> f64 {
        self.start + self.length
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoTrack {
    pub name: String,
    pub muted: bool,
    pub height: i32,
    pub colour: u32,
    pub clips: Vec<VideoClip>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoSettings {
    pub rate: Rate,
    pub start_timecode: f64,
    pub rate_from_video: bool,
    pub show_timecode_ruler: bool,
    pub burn_in: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            rate: Rate { num: 25, den: 1, drop: false },
            start_timecode: 0.0,
            rate_from_video: true,
            show_timecode_ruler: true,
            burn_in: false,
        }
    }
}

pub mod videotrack {
    use super::*;

    // The frame a track shows at song time `songSeconds`.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Showing {
        pub clip: i32,
        pub file_seconds: f64,
    }

    fn sort_clips(track: &mut VideoTrack) {
        track.clips.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    }

    // Cuts the other clips where `keep` covers them (a clip fully under it goes).
    fn clear_under(track: &mut VideoTrack, keep: usize) {
        let k = track.clips[keep].clone();
        let mut out: Vec<VideoClip> = Vec::new();
        for (i, c) in track.clips.iter().enumerate() {
            let mut c = c.clone();
            if i == keep || c.end() <= k.start + 1e-9 || c.start >= k.end() - 1e-9 {
                out.push(c);
                continue;
            }
            if c.start < k.start {
                // the part before `keep` stays (and a part after it, when `keep` sits inside)
                let mut head = c.clone();
                head.length = k.start - c.start;
                out.push(head);
                if c.end() > k.end() {
                    let mut tail = c.clone();
                    tail.offset += k.end() - c.start;
                    tail.start = k.end();
                    tail.length = c.end() - k.end();
                    tail.uid = c.uid ^ 0x9e37_79b9_7f4a_7c15;
                    out.push(tail);
                }
            } else if c.end() > k.end() {
                c.offset += k.end() - c.start;
                c.length = c.end() - k.end();
                c.start = k.end();
                out.push(c);
            }
            // (else entirely covered: removed)
        }
        track.clips = out;
        sort_clips(track);
    }

    fn index_of_uid(track: &VideoTrack, uid: u64, start: f64) -> i32 {
        for (i, c) in track.clips.iter().enumerate() {
            if c.uid == uid && (c.start - start).abs() < 1e-9 {
                return i as i32;
            }
        }
        -1
    }

    pub fn showing(track: &VideoTrack, song_seconds: f64) -> Option<Showing> {
        if track.muted {
            return None;
        }
        // the last clip starting at or before t (clips are sorted and do not overlap)
        let idx = track.clips.partition_point(|c| c.start <= song_seconds);
        if idx == 0 {
            return None;
        }
        let c = &track.clips[idx - 1];
        if song_seconds >= c.end() {
            return None;
        }
        Some(Showing { clip: (idx - 1) as i32, file_seconds: c.offset + (song_seconds - c.start) })
    }

    pub fn timecode_of(v: &VideoSettings, song_seconds: f64) -> f64 {
        v.start_timecode + song_seconds
    }

    pub fn song_of(v: &VideoSettings, timecode_seconds: f64) -> f64 {
        timecode_seconds - v.start_timecode
    }

    // Adds a clip of the whole file (`duration` seconds) at `start`; returns its index.
    pub fn add_clip(track: &mut VideoTrack, path: &str, start: f64, duration: f64, uid: u64) -> i32 {
        let c = VideoClip {
            path: path.to_string(),
            start: start.max(0.0),
            offset: 0.0,
            length: if duration > 0.0 { duration } else { 10.0 },
            duration: duration.max(0.0),
            uid,
        };
        let start = c.start;
        track.clips.push(c);
        clear_under(track, track.clips.len() - 1);
        index_of_uid(track, uid, start)
    }

    // Moves clip `index` to start at `start` (≥ 0); returns its new index.
    pub fn move_clip(track: &mut VideoTrack, index: i32, start: f64) -> i32 {
        if index < 0 || index >= track.clips.len() as i32 {
            return -1;
        }
        let i = index as usize;
        track.clips[i].start = start.max(0.0);
        let uid = track.clips[i].uid;
        let s = track.clips[i].start;
        clear_under(track, i);
        index_of_uid(track, uid, s)
    }

    // Trims the head to `newStart` (the file's offset follows).
    pub fn trim_start(clip: &mut VideoClip, new_start: f64, min_length: f64) {
        // the head can't go before the file's start nor past the end minus minLength
        let earliest = clip.start - clip.offset;
        let new_start = new_start.clamp(earliest.max(0.0), clip.end() - min_length);
        let delta = new_start - clip.start;
        clip.offset += delta;
        clip.length -= delta;
        clip.start = new_start;
    }

    // Trims the tail to `newEnd`.
    pub fn trim_end(clip: &mut VideoClip, new_end: f64, min_length: f64) {
        let latest = if clip.duration > 0.0 { clip.start + (clip.duration - clip.offset) } else { 1e12 };
        let new_end = new_end.clamp(clip.start + min_length, (clip.start + min_length).max(latest));
        clip.length = new_end - clip.start;
    }

    // Splits clip `index` at song time `at` (inside it): the right part is inserted after it with `uid`.
    pub fn split_clip(track: &mut VideoTrack, index: i32, at: f64, uid: u64) -> bool {
        if index < 0 || index >= track.clips.len() as i32 {
            return false;
        }
        let i = index as usize;
        let c = track.clips[i].clone();
        if at <= c.start + 1e-6 || at >= c.end() - 1e-6 {
            return false;
        }
        let mut right = c.clone();
        right.uid = uid;
        right.offset += at - c.start;
        right.start = at;
        right.length = c.end() - at;
        track.clips[i].length = at - c.start;
        track.clips.insert(i + 1, right);
        true
    }

    // Snaps a song time to the project's frame grid (on the timecode clock).
    pub fn snap_to_frame(v: &VideoSettings, song_seconds: f64) -> f64 {
        let tc = timecode_of(v, song_seconds);
        let f = (tc * v.rate.fps() + 0.5).floor();
        song_of(v, frame_start(f as i64, &v.rate))
    }

    // The end of the last video clip (seconds), 0 without any.
    pub fn video_end(tracks: &[VideoTrack]) -> f64 {
        let mut e = 0.0f64;
        for t in tracks {
            for c in &t.clips {
                e = e.max(c.end());
            }
        }
        e
    }

    // The song tick at a song time (seconds), integrating the tempo map.
    pub fn ticks_for_seconds(song: &crate::song::Song, seconds: f64) -> f64 {
        use crate::song::automation::AutomationTargetKind;
        use crate::song::meter::{PPQ, TICKS_PER_STEP};
        use crate::song::project::PlayMode;
        use crate::song::tempomap;

        if seconds <= 0.0 {
            return 0.0;
        }
        let has_tempo = song.mode == PlayMode::Song
            && song.automations.iter().any(|a| a.target.kind == AutomationTargetKind::Tempo);
        if !has_tempo {
            return seconds * song.bpm.max(1.0) * PPQ as f64 / 60.0;
        }
        // the same 1/16 steps as Song::seconds_for_ticks
        let step = TICKS_PER_STEP;
        let clips = tempomap::tempo_clips(song);
        let mut at = 0.0;
        let mut t = 0i64;
        loop {
            let per_tick = 60.0 / (tempomap::tempo_at_in(song, &clips, t as f64).max(1.0) * PPQ as f64);
            let span = per_tick * step as f64;
            if at + span >= seconds || t > 1 << 40 {
                return t as f64 + (seconds - at) / per_tick;
            }
            at += span;
            t += step;
        }
    }

    // Whether a path names a video file, by its extension.
    pub fn is_video_path(path: &str) -> bool {
        let slash = path.rfind(['/', '\\']);
        let dot = path.rfind('.');
        let Some(dot) = dot else { return false };
        if let Some(slash) = slash {
            if dot < slash {
                return false;
            }
        }
        let ext: String = path[dot + 1..].chars().take(8).flat_map(char::to_lowercase).collect();
        matches!(
            ext.as_str(),
            "mp4"
                | "m4v"
                | "mov"
                | "mkv"
                | "webm"
                | "avi"
                | "wmv"
                | "mxf"
                | "mpg"
                | "mpeg"
                | "m2v"
                | "ts"
                | "m2ts"
                | "mts"
                | "3gp"
                | "flv"
                | "dv"
                | "ogv"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::videotrack::*;
    use super::*;

    fn track_with(clips: Vec<VideoClip>) -> VideoTrack {
        VideoTrack { clips, ..Default::default() }
    }

    fn clip(start: f64, length: f64, uid: u64) -> VideoClip {
        VideoClip { start, length, uid, ..Default::default() }
    }

    #[test]
    fn showing_the_clip_under_the_playhead() {
        let mut t = track_with(vec![clip(0.0, 2.0, 1), clip(5.0, 2.0, 2)]);
        assert_eq!(showing(&t, 1.0), Some(Showing { clip: 0, file_seconds: 1.0 }));
        assert_eq!(showing(&t, 2.0), None);
        assert_eq!(showing(&t, 5.5), Some(Showing { clip: 1, file_seconds: 0.5 }));
        assert_eq!(showing(&t, 7.0), None);
        t.muted = true;
        assert_eq!(showing(&t, 1.0), None);
    }

    #[test]
    fn adding_cuts_what_it_covers() {
        let mut t = track_with(vec![clip(0.0, 10.0, 1)]);
        let i = add_clip(&mut t, "v.mp4", 4.0, 2.0, 2);
        assert_eq!(i, 1);
        assert_eq!(t.clips.len(), 3);
        assert_eq!(t.clips[0].length, 4.0);
        assert_eq!(t.clips[1].start, 4.0);
        assert_eq!(t.clips[1].length, 2.0);
        assert_eq!(t.clips[2].start, 6.0);
        assert_eq!(t.clips[2].offset, 6.0);
        assert_eq!(t.clips[2].length, 4.0);
    }

    #[test]
    fn trimming_and_splitting() {
        let mut c = VideoClip { duration: 10.0, ..clip(1.0, 5.0, 1) };
        trim_start(&mut c, 2.0, 0.5);
        assert_eq!((c.start, c.offset, c.length), (2.0, 1.0, 4.0));
        trim_end(&mut c, 5.0, 0.5);
        assert_eq!(c.length, 3.0);
        let mut t = track_with(vec![c]);
        assert!(split_clip(&mut t, 0, 3.5, 9));
        assert_eq!(t.clips.len(), 2);
        assert_eq!(t.clips[0].length, 1.5);
        assert_eq!(t.clips[1].start, 3.5);
        assert_eq!(t.clips[1].uid, 9);
        assert!(!split_clip(&mut t, 0, 2.0, 10));
    }

    #[test]
    fn timecode_and_frames() {
        let v = VideoSettings { start_timecode: 3600.0, ..Default::default() };
        assert_eq!(timecode_of(&v, 2.0), 3602.0);
        assert_eq!(song_of(&v, 3602.0), 2.0);
        assert!((snap_to_frame(&v, 1.0 / 50.0) - 0.04).abs() < 1e-9);
        assert_eq!(snap_to_frame(&v, 0.01), 0.0);
    }

    #[test]
    fn video_paths_and_end() {
        assert!(is_video_path("/a/b.MP4"));
        assert!(is_video_path("x.mkv"));
        assert!(!is_video_path("x.wav"));
        assert!(!is_video_path("noext"));
        assert!(!is_video_path("/a.mp4/thing"));
        let tracks = vec![track_with(vec![clip(0.0, 2.0, 1), clip(3.0, 4.0, 2)])];
        assert_eq!(video_end(&tracks), 7.0);
        assert_eq!(video_end(&[]), 0.0);
    }
}

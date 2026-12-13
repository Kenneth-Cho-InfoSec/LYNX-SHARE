//! The video lanes' interactions. Port of the non-drawing logic of `VideoLanesView` in
//! `src/ui/VideoTracks.cpp`: importing a video file (which track, the project rate), the drag
//! state (move / trim / divider), deleting and muting, and the hints. Menus, cursors and painting
//! stay in the host.

use lynx_core::song::video::{
    videotrack::{self, add_clip, move_clip, trim_end, trim_start},
    VideoSettings, VideoTrack,
};
use lynx_core::song::Song;
use lynx_core::videotime::nearest_rate;

use crate::video_lanes::Hit;

// The extensions the lanes take (a file drop).
pub const VIDEO_EXTENSIONS: &str = "mp4;m4v;mov;avi;mkv;webm;wmv;flv;mpg;mpeg;ts;gif;ogv;3gp";

pub fn is_video_file(path: &str) -> bool {
    videotrack::is_video_path(path)
}

// Adds a video clip at `song_seconds` on `track` (−1: the first track with room, a new track when
// none has). The first video sets the project's frame rate. Returns the track.
pub fn import_video(
    tracks: &mut Vec<VideoTrack>,
    video: &mut VideoSettings,
    path: &str,
    song_seconds: f64,
    track: i32,
    duration: f64,
    fps: f64,
    uid: u64,
) -> i32 {
    let duration = if duration > 0.0 { duration } else { 10.0 };
    let start = song_seconds.max(0.0);
    let mut t = track;
    if t < 0 || t as usize >= tracks.len() {
        t = -1;
        for (i, tr) in tracks.iter().enumerate() {
            if !tr.clips.iter().any(|c| c.start < start + duration && c.end() > start) {
                t = i as i32;
                break;
            }
        }
        if t < 0 {
            tracks.push(VideoTrack::default());
            t = tracks.len() as i32 - 1;
        }
    }
    if video.rate_from_video {
        if let Some(r) = nearest_rate(fps) {
            video.rate = r;
            video.rate_from_video = false; // (the first video decides; then it is the user's)
        }
    }
    add_clip(&mut tracks[t as usize], path, videotrack::snap_to_frame(video, start), duration, uid);
    t
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DragKind {
    #[default]
    None,
    Move,
    Head,
    Tail,
    Divider,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneDrag {
    pub kind: DragKind,
    pub track: i32,
    pub clip: i32,
    pub grab_offset: f64,
    pub start_height: i32,
}

impl Default for LaneDrag {
    fn default() -> Self {
        Self { kind: DragKind::None, track: -1, clip: -1, grab_offset: 0.0, start_height: 0 }
    }
}

// What a mouse-down on the lanes starts.
pub fn begin_drag(hit: &Hit, song: &Song, seconds_at_x: f64, height: i32) -> LaneDrag {
    let mut d = LaneDrag { start_height: height, ..Default::default() };
    if hit.part == crate::video_lanes::HitPart::Divider {
        d.kind = DragKind::Divider;
        return d;
    }
    if hit.track < 0 || hit.clip < 0 {
        return d;
    }
    let Some(clip) = song.video_tracks[hit.track as usize].clips.get(hit.clip as usize) else { return d };
    d.track = hit.track;
    d.clip = hit.clip;
    d.grab_offset = seconds_at_x - clip.start;
    d.kind = match hit.part {
        crate::video_lanes::HitPart::Head => DragKind::Head,
        crate::video_lanes::HitPart::Tail => DragKind::Tail,
        _ => DragKind::Move,
    };
    d
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragResult {
    None,
    Height(i32),
    Edited { new_index: i32 },
}

// Applies a drag: `at_seconds` = the song time under the mouse, `free` = Alt (off the frame grid).
pub fn apply_drag(
    drag: &mut LaneDrag,
    tracks: &mut [VideoTrack],
    video: &VideoSettings,
    at_seconds: f64,
    free: bool,
    drag_dy: i32,
) -> DragResult {
    match drag.kind {
        DragKind::None => return DragResult::None,
        DragKind::Divider => return DragResult::Height(drag.start_height + drag_dy),
        _ => {}
    }
    if drag.track < 0
        || drag.track as usize >= tracks.len()
        || drag.clip < 0
        || drag.clip as usize >= tracks[drag.track as usize].clips.len()
    {
        return DragResult::None;
    }
    let mut at = at_seconds;
    if drag.kind == DragKind::Move {
        at -= drag.grab_offset;
    }
    if !free {
        at = videotrack::snap_to_frame(video, at.max(0.0));
    }
    let frame = 1.0 / video.rate.fps();
    let t = drag.track as usize;
    let c = drag.clip as usize;
    match drag.kind {
        DragKind::Move => {
            let i = move_clip(&mut tracks[t], drag.clip, at);
            if i >= 0 {
                drag.clip = i;
            }
            DragResult::Edited { new_index: i }
        }
        DragKind::Head => {
            trim_start(&mut tracks[t].clips[c], at, frame);
            DragResult::Edited { new_index: drag.clip }
        }
        DragKind::Tail => {
            trim_end(&mut tracks[t].clips[c], at, frame);
            DragResult::Edited { new_index: drag.clip }
        }
        DragKind::Divider | DragKind::None => DragResult::None,
    }
}

// Right click on a clip (FL's Playlist: deletes it).
pub fn delete_clip(tracks: &mut [VideoTrack], track: i32, clip: i32) -> bool {
    if track < 0 || track as usize >= tracks.len() {
        return false;
    }
    let clips = &mut tracks[track as usize].clips;
    if clip < 0 || clip as usize >= clips.len() {
        return false;
    }
    clips.remove(clip as usize);
    true
}

// The mute LED.
pub fn toggle_mute(tracks: &mut [VideoTrack], track: i32) {
    if track >= 0 && (track as usize) < tracks.len() {
        tracks[track as usize].muted = !tracks[track as usize].muted;
    }
}

// "Video N" when the track has no name.
pub fn track_name(song: &Song, track: i32) -> String {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return String::new();
    }
    let n = &song.video_tracks[track as usize].name;
    if n.is_empty() { format!("Video {}", track + 1) } else { n.clone() }
}

// The lane's colour (a steel blue when unset: video, apart from the audio clips).
pub fn track_colour(song: &Song, track: i32) -> u32 {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return 0;
    }
    let c = song.video_tracks[track as usize].colour;
    if c != 0 { c } else { 0xff4f_7a8f }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hint {
    pub text: String,
    pub detail: String,
}

// The hint for what is under the mouse (the timecode/song time as `detail` where it applies).
pub fn hint_at(song: &Song, hit: &Hit, clip_timecode: impl FnOnce(i32) -> String) -> Hint {
    use crate::video_lanes::HitPart;
    let h = Hint { text: match hit.part {
        HitPart::Divider => "Video tracks: drag to resize, double-click to fit the tracks".into(),
        HitPart::Timecode => "Timecode (click sets the play position, right-click the lane for the frame rate and the start timecode)".into(),
        HitPart::Mute => "Mute the video track".into(),
        HitPart::Header => format!("Video track: double-click or right-click for its menu ({})", track_name(song, hit.track)),
        HitPart::Head | HitPart::Tail => "Drag to trim the video clip (Alt: off the frame grid)".into(),
        HitPart::Body => "Video clip: drag to move (Alt: off the frame grid), double-click opens the video window, right-click deletes, Shift+right-click for its menu".into(),
        HitPart::None => {
            if hit.track >= 0 {
                format!("Video track: drop video files here, double-click opens the video window, right-click for the menu ({})", track_name(song, hit.track))
            } else {
                String::new()
            }
        }
    }, detail: match hit.part {
        HitPart::Body => clip_timecode(hit.clip),
        _ => String::new(),
    } };
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_lanes::{hit_at, HitPart};
    use lynx_core::song::video::VideoClip;
    use lynx_core_j::tempo_map::TempoMap;

    fn clip(start: f64, length: f64, uid: u64) -> VideoClip {
        VideoClip { start, length, uid, ..Default::default() }
    }

    #[test]
    fn importing_places_and_cuts() {
        let mut tracks: Vec<VideoTrack> = Vec::new();
        let mut video = VideoSettings::default();
        assert_eq!(import_video(&mut tracks, &mut video, "a.mp4", 5.0, -1, 2.0, 25.0, 1), 0);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].clips[0].start, 5.0);
        assert_eq!(video.rate.num, 25); // the first video set it
        assert!(!video.rate_from_video);
        // another video over it: a second track; the rate is the user's now
        let rate = video.rate;
        assert_eq!(import_video(&mut tracks, &mut video, "b.mp4", 5.5, -1, 2.0, 30.0, 2), 1);
        assert_eq!(tracks.len(), 2);
        assert_eq!(video.rate, rate);
        // over the first track explicitly: it cuts it
        assert_eq!(import_video(&mut tracks, &mut video, "c.mp4", 5.5, 0, 1.0, 25.0, 3), 0);
        assert_eq!(tracks[0].clips.len(), 3);
        // no duration: 10 s
        let mut t2: Vec<VideoTrack> = Vec::new();
        let mut v2 = VideoSettings::default();
        import_video(&mut t2, &mut v2, "a.mp4", 0.0, -1, 0.0, 0.0, 1);
        assert_eq!(t2[0].clips[0].length, 10.0);
    }

    #[test]
    fn dragging_moves_trims_and_resizes() {
        let mut song = Song::make_default();
        song.video_tracks = vec![VideoTrack { clips: vec![clip(10.0, 20.0, 1)], ..Default::default() }];
        let map = TempoMap::new(&song, 1000.0);
        let x_of = |s: f64| map.ticks(s) as i32;
        let h = hit_at(&song, &map, &|t| t as i32, 100, 500, (x_of(15.0), 20));
        assert_eq!(h.part, HitPart::Body);
        let mut d = begin_drag(&h, &song, 15.0, 500);
        assert_eq!(d.kind, DragKind::Move);
        assert_eq!(d.grab_offset, 5.0);
        // move so that the mouse (15) is at 12: the clip starts at 7
        apply_drag(&mut d, &mut song.video_tracks, &song.video, 12.0, false, 0);
        assert!((song.video_tracks[0].clips[0].start - 7.0).abs() < 1e-9);
        // trim the head
        let h = hit_at(&song, &map, &|t| t as i32, 100, 500, (x_of(7.0), 20));
        assert_eq!(h.part, HitPart::Head);
        let mut d = begin_drag(&h, &song, 7.0, 500);
        apply_drag(&mut d, &mut song.video_tracks, &song.video, 9.0, false, 0);
        assert!((song.video_tracks[0].clips[0].start - 9.0).abs() < 1e-9);
        // the divider
        let mut d = LaneDrag { kind: DragKind::Divider, start_height: 500, ..Default::default() };
        assert_eq!(apply_drag(&mut d, &mut song.video_tracks, &song.video, 0.0, false, -40), DragResult::Height(460));
    }

    #[test]
    fn deleting_muting_names_and_hints() {
        let mut song = Song::make_default();
        song.video_tracks = vec![VideoTrack { clips: vec![clip(0.0, 1.0, 1), clip(2.0, 1.0, 2)], ..Default::default() }];
        assert!(delete_clip(&mut song.video_tracks, 0, 0));
        assert_eq!(song.video_tracks[0].clips.len(), 1);
        assert!(!delete_clip(&mut song.video_tracks, 0, 5));
        toggle_mute(&mut song.video_tracks, 0);
        assert!(song.video_tracks[0].muted);
        assert_eq!(track_name(&song, 0), "Video 1");
        assert_eq!(track_colour(&song, 0), 0xff4f_7a8f);
        song.video_tracks[0].name = "B-roll".into();
        song.video_tracks[0].colour = 0xff112233;
        assert_eq!(track_name(&song, 0), "B-roll");
        assert_eq!(track_colour(&song, 0), 0xff112233);

        let hit = Hit { track: 0, clip: 0, part: HitPart::Body };
        let h = hint_at(&song, &hit, |_| "01:00:02:00".into());
        assert!(h.text.starts_with("Video clip"));
        assert_eq!(h.detail, "01:00:02:00");
        assert!(is_video_file("/a/B.MP4") && !is_video_file("x.wav"));
    }
}

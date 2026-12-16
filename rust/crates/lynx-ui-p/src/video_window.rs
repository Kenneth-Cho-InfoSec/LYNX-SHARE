//! The video window of one video track. Port of the non-drawing logic of `VideoWindow` in
//! `src/ui/VideoTracks.cpp`: the timer tick that picks the clip under the playhead, keeps the
//! decoder's source, the window title, the surface message and the burn-in timecode in step,
//! the decoder size for a surface, the burn-in box and the window's right-click menu.
//! The window, the surface and the decoder thread stay in the host.

use lynx_core::song::video::videotrack::{showing, timecode_of};
use lynx_core::song::Song;
use lynx_core::videotime::format_seconds;

use crate::video_editor_ui::{MenuNode, Rect};
use crate::video_lanes_edit::track_name;

// What one timer tick decided (the host applies it: close / retitle / repaint …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowTick {
    // The track no longer exists: close the window (and stop the timer).
    pub close: bool,
    // An overlay is installed and the play position moved: repaint (the cue signals move).
    pub overlay_repaint: bool,
    // The showing file changed: point the decoder at `source` (empty: none) and resize it.
    pub source_changed: Option<String>,
    // The showing clip's file time to request (only when a picture can be shown).
    pub request_file_seconds: Option<f64>,
    // A new frame (different pixels or a new frame count): the host takes the frame.
    pub new_frame: bool,
    // The message to show instead of a picture (the host clears the image and repaints).
    pub message: Option<String>,
    // The window title changed.
    pub title: Option<String>,
    // The burn-in timecode text changed (empty: no burn-in).
    pub burn_in: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowInputs {
    pub seconds: f64,
    pub playing: bool,
    pub overlay_present: bool,
    // The decoder's frame count and latest frame (the host's queries at this tick).
    pub frame_count: i64,
    pub frame_pixel_changed: bool,
}

// The state `VideoWindow`'s timer carries between ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    shown_path: String,
    frames: i64,
    surface_seconds: f64,
    has_image: bool,
    message: String,
    title: String,
    burn_in: String,
    info_has_video: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self { shown_path: String::new(), frames: -1, surface_seconds: 0.0, has_image: false, message: String::new(), title: String::new(), burn_in: String::new(), info_has_video: false }
    }
}

impl WindowState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shown_path(&self) -> &str {
        &self.shown_path
    }

    // One `timerCallback`. `resolve` is `platform::localFile`, `probe_has_video` the probed
    // picture's presence for the (new) path, `file_exists` / `cannot_read` the file checks.
    pub fn tick(
        &mut self,
        song: &Song,
        track: i32,
        input: &WindowInputs,
        resolve: impl Fn(&str) -> String,
        probe_has_video: impl Fn(&str) -> bool,
        file_exists: impl Fn(&str) -> bool,
        cannot_read: impl Fn(&str) -> String,
    ) -> WindowTick {
        let mut out = WindowTick::default();
        if track < 0 || track as usize >= song.video_tracks.len() {
            out.close = true;
            return out;
        }
        let seconds = input.seconds;
        if input.overlay_present && (seconds - self.surface_seconds).abs() > 1e-6 {
            out.overlay_repaint = true;
        }
        self.surface_seconds = seconds;

        let vt = &song.video_tracks[track as usize];
        let show = showing(vt, seconds);
        let path = match &show {
            Some(s) => resolve(&vt.clips[s.clip as usize].path),
            None => String::new(),
        };
        if path != self.shown_path {
            self.shown_path = path.clone();
            self.info_has_video = !path.is_empty() && probe_has_video(&path);
            out.source_changed = Some(if self.info_has_video { path.clone() } else { String::new() });
            self.frames = -1;
        }

        let name = match &show {
            Some(_) => {
                let file_name = Path_file_name(&path);
                format!("{} - {file_name}", track_name(song, track))
            }
            None => track_name(song, track),
        };
        if name != self.title {
            self.title = name.clone();
            out.title = Some(name);
        }

        if show.is_some() && self.info_has_video {
            out.request_file_seconds = show.map(|s| s.file_seconds);
            out.new_frame = input.frame_pixel_changed || self.frames != input.frame_count;
            if out.new_frame {
                self.frames = input.frame_count;
                // the host's frame may still be empty; it reports validity through the count
                self.has_image = input.frame_count > 0;
            }
            self.message = String::new();
        } else {
            let msg = if show.is_none() {
                if vt.muted {
                    "This video track is muted".to_string()
                } else {
                    "No video at this position".to_string()
                }
            } else if !file_exists(&path) {
                format!("The video was not found:\n{path}")
            } else {
                cannot_read(&path)
            };
            if self.has_image || msg != self.message {
                self.has_image = false;
                self.message = msg.clone();
                out.message = Some(msg);
            }
        }

        let tc = if song.video.burn_in {
            format_seconds(timecode_of(&song.video, seconds), &song.video.rate)
        } else {
            String::new()
        };
        if tc != self.burn_in {
            self.burn_in = tc.clone();
            out.burn_in = Some(tc);
        }
        out
    }
}

// `juce::File(path).getFileName()`: the last path component.
fn Path_file_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(i) => trimmed[i + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

// The decoder size for a surface: the picture fitted into the surface (kept aspect), times the
// display scale. Without a known picture size the surface itself is used.
pub fn window_decoder_size(surface_w: i32, surface_h: i32, info_w: i32, info_h: i32, scale: f64) -> (i32, i32) {
    let (mut w, mut h) = (surface_w, surface_h);
    if info_w > 0 && info_h > 0 {
        let fit = (w as f64 / info_w as f64).min(h as f64 / info_h as f64);
        w = (info_w as f64 * fit).round() as i32;
        h = (info_h as f64 * fit).round() as i32;
    }
    ((w as f64 * scale).round() as i32, (h as f64 * scale).round() as i32)
}

// The burn-in box: white text (its measured width) on a black box, bottom centre. The font
// height is clamped between 14 and 48 (6% of the surface height).
pub fn burn_in_box(surface_w: i32, surface_h: i32, text_width: f64) -> (Rect, f32) {
    let fh = (surface_h as f32 * 0.06).clamp(14.0, 48.0);
    let w = text_width.ceil() as i32 + 16;
    let (h, y) = ((fh * 1.4) as i32, surface_h - (fh * 1.9) as i32);
    (Rect { x: (surface_w - w) / 2, y, w, h }, fh)
}

// The "Video size N%" menu item: the window sized to N% of the picture, plus the frame.
pub fn percent_window_size(info_w: i32, info_h: i32, pct: i32, display_scale: f64, border_lr: i32, border_tb: i32, title_h: i32) -> (i32, i32) {
    (
        (info_w as f64 * pct as f64 / 100.0 / display_scale).round() as i32 + border_lr,
        (info_h as f64 * pct as f64 / 100.0 / display_scale).round() as i32 + border_tb + title_h,
    )
}

// The video window's right-click menu (the sizes are enabled only with a known picture).
pub fn window_menu(burn_in: bool, keep_aspect: bool, always_on_top: bool, full_screen: bool, has_info_width: bool) -> Vec<MenuNode> {
    let item = |label: &str, checked: bool, enabled: bool| MenuNode { label: label.to_string(), checked, enabled, children: Vec::new() };
    let mut m = vec![
        item("Burn-in timecode", burn_in, true),
        item("Keep aspect ratio", keep_aspect, true),
        item("Always on top", always_on_top, true),
        item("Full screen", full_screen, true),
    ];
    for pct in [50, 100, 200] {
        m.push(item(&format!("Video size {pct}%"), false, has_info_width));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::video::{VideoClip, VideoTrack};
    use lynx_core::song::Song;

    fn song() -> Song {
        let mut s = Song::make_default();
        s.video_tracks = vec![VideoTrack {
            clips: vec![VideoClip { path: "/v/clip.mp4".into(), start: 10.0, offset: 2.0, length: 10.0, duration: 12.0, uid: 1 }],
            ..Default::default()
        }];
        s
    }

    fn input(seconds: f64) -> WindowInputs {
        WindowInputs { seconds, playing: true, overlay_present: false, frame_count: 0, frame_pixel_changed: false }
    }

    #[test]
    fn a_missing_track_closes_the_window() {
        let mut w = WindowState::new();
        let s = song();
        assert!(w.tick(&s, 1, &input(0.0), |p| p.into(), |_| true, |_| true, |_| "no".into()).close);
        assert!(w.tick(&s, -1, &input(0.0), |p| p.into(), |_| true, |_| true, |_| "no".into()).close);
    }

    #[test]
    fn the_showing_clip_drives_source_title_and_request() {
        let mut w = WindowState::new();
        let s = song();
        // before the clip: no picture, no source, the track's name alone
        let t = w.tick(&s, 0, &input(5.0), |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert!(!t.close && t.source_changed.is_none() && t.request_file_seconds.is_none());
        assert_eq!(t.message.as_deref(), Some("No video at this position"));
        assert_eq!(t.title.as_deref(), Some("Video 1"));
        // at 12 s the clip shows (file time 2 + 2): a new source, the file name in the title
        let t = w.tick(&s, 0, &input(12.0), |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert_eq!(t.source_changed.as_deref(), Some("/v/clip.mp4"));
        assert_eq!(t.request_file_seconds, Some(4.0));
        assert_eq!(t.title.as_deref(), Some("Video 1 - clip.mp4"));
        assert_eq!(t.message, None);
        // staying on the same clip: no new source, no new title, no repeated message
        let t = w.tick(&s, 0, &input(13.0), |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert!(t.source_changed.is_none() && t.title.is_none() && t.message.is_none());
        assert_eq!(t.request_file_seconds, Some(5.0));
        // past the clip: the source is dropped and the message comes back
        let t = w.tick(&s, 0, &input(25.0), |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert_eq!(t.source_changed.as_deref(), Some(""));
        assert_eq!(t.message.as_deref(), Some("No video at this position"));
    }

    #[test]
    fn muted_missing_and_unreadable_messages() {
        let mut s = song();
        s.video_tracks[0].muted = true;
        let mut w = WindowState::new();
        let t = w.tick(&s, 0, &input(12.0), |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert_eq!(t.message.as_deref(), Some("This video track is muted"));
        assert!(t.source_changed.is_none());

        let s = song();
        // a showing clip whose file is gone
        let mut w = WindowState::new();
        let t = w.tick(&s, 0, &input(12.0), |p| p.into(), |_| false, |_| false, |_| "no".into());
        assert_eq!(t.message.as_deref(), Some("The video was not found:\n/v/clip.mp4"));
        assert_eq!(t.source_changed.as_deref(), Some("")); // no picture to decode
        // a showing file no decoder reads
        let mut w = WindowState::new();
        let t = w.tick(&s, 0, &input(12.0), |p| p.into(), |_| true, |_| true, |p| format!("cannot read {p}") );
        assert_eq!(t.message.as_deref(), Some("cannot read /v/clip.mp4"));
    }

    #[test]
    fn the_overlay_repaints_only_when_the_position_moves() {
        let mut w = WindowState::new();
        let s = song();
        let mut i = input(12.0);
        i.overlay_present = true;
        assert!(w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).overlay_repaint);
        // the same position again, and a move of exactly the threshold, do not repaint
        assert!(!w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).overlay_repaint);
        i.seconds = 12.0 + 1e-6;
        assert!(!w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).overlay_repaint);
        i.seconds = 12.0 + 1e-5;
        assert!(w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).overlay_repaint);
        // without an overlay there is never an overlay repaint
        i.overlay_present = false;
        i.seconds = 20.0;
        assert!(!w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).overlay_repaint);
    }

    #[test]
    fn new_frames_follow_the_count_and_the_burn_in_tracks() {
        let mut s = song();
        s.video.burn_in = true;
        s.video.start_timecode = 3600.0; // the song starts at 01:00:00:00
        let mut w = WindowState::new();
        let mut i = input(12.0);
        i.frame_count = 3;
        let t = w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert!(t.new_frame); // frames was reset to -1 with the source
        assert_eq!(t.burn_in.as_deref(), Some("01:00:12:00"));
        // same count, same pixels: nothing new; a pixel change alone is a new frame
        let t = w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert!(!t.new_frame && t.burn_in.is_none());
        i.frame_pixel_changed = true;
        assert!(w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into()).new_frame);
        // turning the burn-in off clears the text once
        s.video.burn_in = false;
        let t = w.tick(&s, 0, &i, |p| p.into(), |_| true, |_| true, |_| "no".into());
        assert_eq!(t.burn_in.as_deref(), Some(""));
    }

    #[test]
    fn sizes_boxes_and_the_menu() {
        // the fit is exact; an unknown size falls back to the surface; the scale multiplies after
        assert_eq!(window_decoder_size(400, 300, 1920, 1080, 1.0), (400, 225));
        assert_eq!(window_decoder_size(400, 300, 0, 0, 2.0), (800, 600));
        assert_eq!(window_decoder_size(400, 300, 1920, 1080, 1.5), (600, 338)); // 337.5 rounds up
        // 6% of 300 = 18 px font; the box is centred, 1.9 em from the bottom
        let (b, fh) = burn_in_box(400, 300, 100.2);
        assert_eq!(fh, 18.0);
        assert_eq!(b, Rect { x: (400 - 117) / 2, y: 300 - 34, w: 117, h: 25 });
        let (_, fh) = burn_in_box(400, 100, 0.0);
        assert_eq!(fh, 14.0); // clamped up
        let (_, fh) = burn_in_box(400, 2000, 0.0);
        assert_eq!(fh, 48.0); // clamped down
        // 50% of 1920×1080 at 2x, plus frame and title bar
        assert_eq!(percent_window_size(1920, 1080, 50, 2.0, 16, 8, 28), (480 + 16, 270 + 8 + 28));
        let m = window_menu(true, false, true, false, false);
        assert_eq!(m.len(), 7);
        assert!(m[0].checked && m[1].enabled && !m[2].checked == false);
        assert!(m[4..].iter().all(|n| !n.enabled && n.label.starts_with("Video size")));
        assert!(window_menu(false, false, false, false, true)[6].enabled);
    }
}

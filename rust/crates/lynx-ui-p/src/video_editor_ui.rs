//! The decisions of the video UI as data: the video surface's message and status line, the
//! locate button, the thumbnail strip's geometry, the overlay's shapes, the menus' items and the
//! file chooser's filters. Port of the corresponding parts of `src/ui/VideoTracks.cpp`,
//! `src/ui/VideoPlayerView.cpp` and the overlay in `src/ui/AdrWindow.cpp`. The widgets draw them.

use lynx_core_j::video_player::{format_time, time_display_name, Info, Settings};

// The video extensions both choosers offer.
pub const VIDEO_EXTENSIONS: &str =
    "mp4;m4v;mov;avi;mkv;webm;wmv;flv;mpg;mpeg;ts;gif;ogv;3gp";

// "*.mp4;*.m4v;…" for a file chooser.
pub fn video_file_patterns() -> String {
    VIDEO_EXTENSIONS.split(';').map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

// Whether a drop of `files` is of interest (any video).
pub fn is_interested_in_files(files: &[String]) -> bool {
    files.iter().any(|f| crate::video_lanes_edit::is_video_file(f))
}

// What the video surface says (the picture's message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceMessage {
    NoDecoder,
    NoVideo,
    NotFound(String),
    Unreadable(String),
    None,
}

pub fn surface_message(path: &str, exists: bool, has_video: bool, can_decode: bool) -> SurfaceMessage {
    if !can_decode {
        return SurfaceMessage::NoDecoder;
    }
    if path.is_empty() {
        return SurfaceMessage::NoVideo;
    }
    if !exists {
        return SurfaceMessage::NotFound(path.to_string());
    }
    if !has_video {
        return SurfaceMessage::Unreadable(path.to_string());
    }
    SurfaceMessage::None
}

// The "Locate ffmpeg" button: no decoder at all, or a readable file no ffmpeg could read.
pub fn locate_button_visible(can_decode: bool, unreadable: bool, has_ffmpeg: bool) -> bool {
    !can_decode || (unreadable && !has_ffmpeg)
}

// The panel's status line: size, rate, length, sound, backend, then the delay.
pub fn status_line(info: &Info, backend: &str, delay_seconds: f64, time_display: i32) -> String {
    let mut s = String::new();
    if info.has_video {
        let fps = format!("{:.3}", info.fps);
        let fps = fps.trim_end_matches('0').trim_end_matches('.');
        s += &format!(
            "{}x{}, {} fps, {}{}, {}",
            info.width,
            info.height,
            fps,
            format_time(info.duration, 0, info.fps),
            if info.has_audio { "" } else { ", no sound" },
            backend
        );
    }
    if delay_seconds > 0.0 {
        s += &format!("  |  Delay playback by {}", format_time(delay_seconds, time_display, info.fps));
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

// Where the picture is drawn: the whole surface, or (keeping the aspect) the centred fit.
pub fn fit_picture(image_w: i32, image_h: i32, bounds: Rect, keep_aspect: bool) -> Rect {
    if !keep_aspect || image_w <= 0 || image_h <= 0 {
        return bounds;
    }
    let scale = (bounds.w as f64 / image_w as f64).min(bounds.h as f64 / image_h as f64);
    let w = (image_w as f64 * scale).round() as i32;
    let h = (image_h as f64 * scale).round() as i32;
    Rect { x: bounds.x + (bounds.w - w) / 2, y: bounds.y + (bounds.h - h) / 2, w, h }
}

// The size the decoder is asked for: the picture's, scaled to fit the surface and the display's
// DPI (never above 1:1).
pub fn decoder_size(info_w: i32, info_h: i32, bounds: Rect, dpi: f32) -> Option<(i32, i32)> {
    if info_w <= 0 || info_h <= 0 || bounds.w <= 0 || bounds.h <= 0 {
        return None;
    }
    let scale = (1.0f64).min((bounds.w as f64 / info_w as f64).min(bounds.h as f64 / info_h as f64));
    let s = (1.0f64).min(scale * dpi.max(1.0) as f64);
    Some(((info_w as f64 * s).round() as i32, (info_h as f64 * s).round() as i32))
}

// The song tick a video time seeks to (slaved): video time → song seconds → ticks.
pub fn seek_song_ticks(video_seconds: f64, settings: &Settings, bpm: f64, ppq: i64) -> i64 {
    let song = video_seconds - crate::video_player_view::seconds(settings.start)
        + crate::video_player_view::seconds(settings.delay);
    (song.max(0.0) * bpm.max(1.0) / 60.0 * ppq as f64).round() as i64
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn reduced(&self, n: i32) -> Rect {
        Rect { x: self.x + n, y: self.y + n, w: (self.w - 2 * n).max(0), h: (self.h - 2 * n).max(0) }
    }
    pub fn with_trimmed_top(&self, n: i32) -> Rect {
        Rect { y: self.y + n, h: (self.h - n).max(0), ..*self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CueCard {
    pub band: Rect,
    pub font_size: f32,
    pub text: String,
    pub bright: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct OverlayGeometry {
    pub streamer: Option<Rect>,
    pub punch: Option<Rect>,
    pub cue_card: Option<CueCard>,
    pub record_dot: Option<Rect>,
}

// The ADR signals over a video picture: the streamer band, the punch ellipse, the cue card and the
// record dot.
#[allow(clippy::too_many_arguments)]
pub fn overlay_geometry(
    picture: Rect,
    streamer: Option<f64>,
    punch: bool,
    in_line: bool,
    primed: bool,
    line: &str,
    character: &str,
    recording: bool,
) -> OverlayGeometry {
    let mut g = OverlayGeometry::default();
    if let Some(s) = streamer {
        // a vertical band a twentieth of the picture wide, left to right, at the right edge at the in point
        let w = 6.max(picture.w / 40);
        let x = picture.x + (s * (picture.w - w) as f64).round() as i32;
        g.streamer = Some(Rect { x, y: picture.y, w, h: picture.h });
    }
    if punch {
        let size = (picture.h as f32 * 0.3) as i32;
        g.punch = Some(Rect {
            x: picture.x + (picture.w - size) / 2,
            y: picture.y + (picture.h - size) / 2,
            w: size,
            h: size,
        });
    }
    if in_line || primed {
        let band = picture.with_trimmed_top(picture.h * 3 / 4).reduced(8);
        let text = if character.is_empty() {
            line.to_string()
        } else {
            format!("{}: {line}", character.to_uppercase())
        };
        g.cue_card = Some(CueCard {
            band,
            font_size: (picture.h as f32 * 0.05).clamp(12.0, 30.0),
            text,
            bright: in_line,
        });
    }
    if recording && in_line {
        g.record_dot = Some(Rect { x: picture.right() - 24, y: picture.y + 10, w: 12, h: 12 });
    }
    g
}

// --- the thumbnail strip -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbLayout {
    pub w: i32,
    pub h: i32,
    pub interval: f64,
    pub count: usize,
}

// The strip's image size, spacing and count for a video (None: nothing to make).
pub fn thumb_layout(info: &Info) -> Option<ThumbLayout> {
    if !info.has_video || info.duration <= 0.0 || info.width <= 0 || info.height <= 0 {
        return None;
    }
    let h = 54;
    let w = ((h as f64 * info.width as f64 / info.height as f64).round() as i32).clamp(24, 128) & !1;
    let interval = (info.duration / 300.0).max(0.5);
    let count = (info.duration / interval).ceil() as usize;
    Some(ThumbLayout { w, h, interval, count })
}

// The thumbnail of a file time (clamped to the strip).
pub fn thumb_index(count: usize, interval: f64, file_seconds: f64) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(((file_seconds / interval).floor() as i64).clamp(0, count as i64 - 1) as usize)
}

// The nearest decoded thumbnail (earlier first).
pub fn nearest_ready(ready: &[bool], i: usize) -> Option<usize> {
    let n = ready.len();
    for d in 0..n {
        if i >= d && d <= i && ready[i - d] {
            return Some(i - d);
        }
        if i + d < n && ready[i + d] {
            return Some(i + d);
        }
    }
    None
}

// The one ffmpeg process that makes a whole strip.
pub fn thumb_ffmpeg_args(ffmpeg: &str, path: &str, layout: ThumbLayout) -> Vec<String> {
    [
        ffmpeg,
        "-nostdin",
        "-v",
        "quiet",
        "-i",
        path,
        "-an",
        "-sn",
        "-vf",
        &format!("fps=1/{:.6},scale={}:{}", layout.interval, layout.w, layout.h),
        "-pix_fmt",
        "bgra",
        "-f",
        "rawvideo",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

// --- the menus ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MenuNode {
    pub label: String,
    pub checked: bool,
    pub enabled: bool,
    pub children: Vec<MenuNode>,
}

impl MenuNode {
    fn item(label: &str) -> Self {
        Self { label: label.into(), enabled: true, ..Default::default() }
    }
    fn checked(label: &str, checked: bool) -> Self {
        Self { checked, ..Self::item(label) }
    }
}

pub const TRACK_SIZES: [i32; 4] = [36, 60, 90, 140];

// The header's right-click menu.
pub fn header_menu(muted: bool, lane_height: i32) -> Vec<MenuNode> {
    vec![
        MenuNode::item("Rename and color..."),
        MenuNode::checked("Mute", muted),
        MenuNode::item("Open the video window"),
        MenuNode {
            label: "Size".into(),
            enabled: true,
            children: TRACK_SIZES.iter().map(|&px| MenuNode::checked(&format!("{px} px"), lane_height == px)).collect(),
            ..Default::default()
        },
        MenuNode::item("Add a video track"),
        MenuNode::item("Delete this video track"),
    ]
}

// The lanes' right-click menu (the clip's items when one is under the mouse, then the view's).
pub fn lane_menu(has_clip: bool, track: i32, rates: &[(String, bool)], show_timecode: bool, burn_in: bool) -> Vec<MenuNode> {
    let mut m = Vec::new();
    if has_clip {
        m.extend([
            MenuNode::item("Split at the play position"),
            MenuNode::item("Move the clip's start to the play position"),
            MenuNode::item("Clip start timecode..."),
            MenuNode::item("Extract the sound to an audio clip"),
            MenuNode::item("Delete"),
        ]);
    }
    m.push(MenuNode::item("Import video file..."));
    m.push(MenuNode::item("Add a video track"));
    if track >= 0 {
        m.push(MenuNode::item("Open the video window"));
    }
    m.push(MenuNode {
        label: "Frame rate".into(),
        enabled: true,
        children: rates.iter().map(|(name, on)| MenuNode::checked(name, *on)).collect(),
        ..Default::default()
    });
    m.push(MenuNode::item("Start timecode..."));
    m.push(MenuNode::checked("Timecode ruler", show_timecode));
    m.push(MenuNode::checked("Burn-in timecode", burn_in));
    m
}

// The Video Player's time display submenu (FL's order: 72 before 60; Auto last).
pub fn time_display_menu(current: i32, video_fps: f64) -> Vec<MenuNode> {
    use lynx_core_j::video_player::time_display::*;
    let order = [
        HMS, SMPTE23976, SMPTE24, SMPTE25, SMPTE2997DROP, SMPTE2997, SMPTE30, SMPTE48, SMPTE50, SMPTE5994DROP, SMPTE5994,
        SMPTE72, SMPTE60, SMPTE120, SMPTEAUTO,
    ];
    order
        .iter()
        .map(|&mode| {
            let auto = mode == SMPTEAUTO;
            let text = if mode == HMS {
                "Hours:Minutes:Seconds:Ms".to_string()
            } else if auto {
                format!("SMPTE (Auto : {video_fps:.2} fps)")
            } else {
                time_display_name(mode).to_string()
            };
            MenuNode {
                label: text,
                checked: current == mode,
                enabled: !auto || (video_fps > 0.0 && video_fps <= 120.0),
                children: Vec::new(),
            }
        })
        .collect()
}

// The Video Player's options menu.
pub fn player_menu(settings: &Settings, has_audio: bool, video_fps: f64) -> Vec<MenuNode> {
    let m = vec![
        MenuNode::checked("Enable audio", settings.enable_audio),
        MenuNode::checked("Dock control panel", settings.dock),
        MenuNode::checked("Keep aspect ratio", settings.keep_aspect),
        MenuNode {
            label: "Time display".into(),
            enabled: true,
            children: time_display_menu(settings.time_display, video_fps),
            ..Default::default()
        },
        MenuNode { label: "Send audio to playlist".into(), enabled: has_audio, ..Default::default() },
        MenuNode {
            label: "Delay playback".into(),
            enabled: true,
            children: vec![
                MenuNode {
                    label: format!(
                        "Delay playback by {}",
                        format_time(crate::video_player_view::seconds(settings.delay), settings.time_display, video_fps)
                    ),
                    enabled: false,
                    ..Default::default()
                },
                MenuNode::item("Set..."),
                MenuNode::item("Delay playback until the song position"),
                MenuNode::checked("No delay", settings.delay != 0),
            ],
            ..Default::default()
        },
        MenuNode::item("Locate ffmpeg..."),
    ];
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_and_status() {
        assert_eq!(surface_message("/v", true, true, false), SurfaceMessage::NoDecoder);
        assert_eq!(surface_message("", false, false, true), SurfaceMessage::NoVideo);
        assert_eq!(surface_message("/v", false, false, true), SurfaceMessage::NotFound("/v".into()));
        assert_eq!(surface_message("/v", true, false, true), SurfaceMessage::Unreadable("/v".into()));
        assert_eq!(surface_message("/v", true, true, true), SurfaceMessage::None);
        assert!(locate_button_visible(false, false, false));
        assert!(locate_button_visible(true, true, false));
        assert!(!locate_button_visible(true, true, true));

        let info = Info { duration: 62.5, fps: 29.97, width: 1280, height: 720, has_video: true, has_audio: true };
        assert_eq!(status_line(&info, "ffmpeg", 0.0, 0), "1280x720, 29.97 fps, 0:01:02:500, ffmpeg");
        let silent = Info { has_audio: false, fps: 25.0, duration: 1.0, ..info };
        assert!(status_line(&silent, "native", 2.0, 0).contains("25 fps, 0:00:01:000, no sound, native  |  Delay playback by 0:00:02:000"));
    }

    #[test]
    fn the_overlay_shapes() {
        let picture = Rect { x: 10, y: 20, w: 400, h: 200 };
        let g = overlay_geometry(picture, Some(0.5), true, true, false, "Hello", "Ana", true);
        // band: max(6, 10) wide, half way across 390 px
        assert_eq!(g.streamer, Some(Rect { x: 10 + 195, y: 20, w: 10, h: 200 }));
        // punch: 60 px in the middle
        assert_eq!(g.punch, Some(Rect { x: 10 + 170, y: 20 + 70, w: 60, h: 60 }));
        let card = g.cue_card.unwrap();
        assert_eq!(card.text, "ANA: Hello");
        assert!(card.bright);
        assert_eq!(card.font_size, 12.0); // 200 × 0.05 clamped up to 12
        assert_eq!(card.band, Rect { x: 10, y: 20 + 150, w: 400, h: 50 }.reduced(8));
        assert_eq!(g.record_dot, Some(Rect { x: 410 - 24, y: 30, w: 12, h: 12 }));
        // the line primed before the in point is dim
        let p = overlay_geometry(picture, None, false, false, true, "Hi", "", false);
        assert!(p.streamer.is_none() && p.punch.is_none() && p.record_dot.is_none());
        assert!(!p.cue_card.unwrap().bright);
    }

    // juce::Rectangle: getRight() = x + w, withTrimmedTop(n) keeps x/w and clamps h at 0.
    #[test]
    fn the_rect_helpers() {
        let r = Rect { x: 10, y: 20, w: 400, h: 200 };
        assert_eq!(r.right(), 410);
        assert_eq!(r.with_trimmed_top(50), Rect { x: 10, y: 70, w: 400, h: 150 });
        assert_eq!(r.with_trimmed_top(0), r);
        // trimming past the height leaves an empty rect at the new top
        assert_eq!(r.with_trimmed_top(250), Rect { x: 10, y: 270, w: 400, h: 0 });
    }

    #[test]
    fn the_thumbnail_strip() {
        let info = Info { duration: 300.0, fps: 25.0, width: 1920, height: 1080, has_video: true, has_audio: false };
        let l = thumb_layout(&info).unwrap();
        assert_eq!(l.h, 54);
        assert_eq!(l.w, 96); // 54 × 16/9, even
        assert_eq!(l.interval, 1.0); // 300 / 300
        assert_eq!(l.count, 300);
        assert_eq!(thumb_index(l.count, l.interval, 0.0), Some(0));
        assert_eq!(thumb_index(l.count, l.interval, 12.9), Some(12));
        assert_eq!(thumb_index(l.count, l.interval, 9999.0), Some(299));
        assert_eq!(thumb_index(0, 1.0, 0.0), None);
        assert!(thumb_layout(&Info { has_video: false, ..info }).is_none());
        let ready = [false, true, false, true];
        assert_eq!(nearest_ready(&ready, 2), Some(1)); // at the same distance the earlier one wins
        assert_eq!(nearest_ready(&ready, 0), Some(1));
        let args = thumb_ffmpeg_args("/ff", "/v.mp4", l);
        assert_eq!(args[0], "/ff");
        assert_eq!(args[args.len() - 1], "-");
        assert!(args.contains(&"fps=1/1.000000,scale=96:54".to_string()));
    }

    #[test]
    fn the_menus() {
        let h = header_menu(true, 90);
        assert_eq!(h[0].label, "Rename and color...");
        assert!(h[1].checked); // Mute
        assert_eq!(h[3].children.len(), 4);
        assert!(h[3].children[2].checked); // 90 px
        let rates = [("25 fps".to_string(), true), ("29.97 fps drop frame".to_string(), false)];
        let m = lane_menu(true, 0, &rates, true, false);
        assert_eq!(m[0].label, "Split at the play position");
        assert_eq!(m[5].label, "Import video file...");
        assert!(m.iter().any(|n| n.label == "Frame rate" && n.children[0].checked));
        assert!(m.iter().any(|n| n.label == "Timecode ruler" && n.checked));
        let no_track = lane_menu(false, -1, &rates, false, true);
        assert!(!no_track.iter().any(|n| n.label == "Open the video window"));
        assert!(no_track.iter().any(|n| n.label == "Burn-in timecode" && n.checked));
        assert_eq!(video_file_patterns().split(';').count(), VIDEO_EXTENSIONS.split(';').count());
        assert!(is_interested_in_files(&["/a/b.MP4".into(), "x.txt".into()]));
        assert!(!is_interested_in_files(&["x.txt".into()]));
    }

    #[test]
    fn the_editor_geometry_and_menus() {
        let bounds = Rect { x: 0, y: 0, w: 400, h: 300 };
        // 16:9 in a 400×300 area: 400×225, centred vertically
        assert_eq!(fit_picture(1920, 1080, bounds, true), Rect { x: 0, y: 37, w: 400, h: 225 });
        assert_eq!(fit_picture(1920, 1080, bounds, false), bounds);
        // the decoder is never asked for more than 1:1
        assert_eq!(decoder_size(1280, 720, bounds, 1.0), Some((400, 225)));
        assert_eq!(decoder_size(100, 100, bounds, 2.0), Some((100, 100)));
        assert_eq!(decoder_size(0, 100, bounds, 1.0), None);

        let mut s = Settings::default();
        s.start = 2 * crate::video_player_view::units(1.0);
        s.delay = crate::video_player_view::units(0.5);
        // video 3 s = song 3 - 2 + 0.5 = 1.5 s at 120 BPM = 3 beats
        assert_eq!(seek_song_ticks(3.0, &s, 120.0, 960), 2880);
        assert_eq!(seek_song_ticks(1.0, &s, 120.0, 960), 0); // clamped before 0

        let display = time_display_menu(0, 29.97);
        assert_eq!(display.len(), 15);
        assert_eq!(display[0].label, "Hours:Minutes:Seconds:Ms");
        assert!(display[0].checked);
        assert_eq!(display[11].label, "SMPTE (72 fps NONDROP)"); // FL's order: 72 before 60
        assert_eq!(display[14].label, "SMPTE (Auto : 29.97 fps)");
        assert!(display[14].enabled);
        assert!(!time_display_menu(0, 200.0)[14].enabled); // Auto only up to 120

        let pm = player_menu(&s, true, 29.97);
        assert_eq!(pm[0].label, "Enable audio");
        assert!(pm[3].children[0].checked);
        assert!(pm[4].enabled); // send audio: there is some
        assert!(!player_menu(&s, false, 0.0)[4].enabled);
        let delay = &pm[5].children;
        assert!(delay[0].label.starts_with("Delay playback by 0:00:00:500"));
        assert!(delay[3].checked); // No delay is "checked" when there is one
        assert_eq!(pm[6].label, "Locate ffmpeg...");
    }

    #[test]
    fn the_thumbnail_geometry_clamps_and_times() {
        let base = Info { duration: 100.0, fps: 25.0, width: 1920, height: 1080, has_video: true, has_audio: false };
        // a very narrow picture: the 24 px floor (even); a very wide one: the 128 px ceiling
        assert_eq!(thumb_layout(&Info { width: 100, height: 1000, ..base }).unwrap().w, 24);
        assert_eq!(thumb_layout(&Info { width: 10000, height: 100, ..base }).unwrap().w, 128);
        // a short video: at least 0.5 s between thumbnails, one thumbnail
        let short = thumb_layout(&Info { duration: 0.1, ..base }).unwrap();
        assert_eq!((short.interval, short.count), (0.5, 1));
        // a long one: 300 thumbnails
        let long = thumb_layout(&Info { duration: 30000.0, ..base }).unwrap();
        assert_eq!((long.interval, long.count), (100.0, 300));
        // nothing to make
        assert!(thumb_layout(&Info { duration: 0.0, ..base }).is_none());
        assert!(thumb_layout(&Info { width: 0, ..base }).is_none());
        // the index is clamped to the strip, and a boundary goes to the later thumbnail
        assert_eq!(thumb_index(300, 1.0, -1.0), Some(0));
        assert_eq!(thumb_index(300, 1.0, 1.0), Some(1));
        assert_eq!(thumb_index(300, 1.0, 299.9), Some(299));
        // nothing decoded yet
        assert_eq!(nearest_ready(&[false, false], 0), None);
    }

    #[test]
    fn the_overlay_edges() {
        // a narrow picture: the streamer is at least 6 px
        let narrow = Rect { x: 0, y: 0, w: 100, h: 100 };
        assert_eq!(overlay_geometry(narrow, Some(0.0), false, false, false, "", "", false).streamer, Some(Rect { x: 0, y: 0, w: 6, h: 100 }));
        assert_eq!(overlay_geometry(narrow, Some(1.0), false, false, false, "", "", false).streamer, Some(Rect { x: 94, y: 0, w: 6, h: 100 }));
        // the font is clamped between 12 and 30
        let tall = Rect { x: 0, y: 0, w: 200, h: 1000 };
        let card = overlay_geometry(tall, None, false, true, false, "Hi", "", false).cue_card.unwrap();
        assert_eq!(card.font_size, 30.0);
        assert_eq!(card.band, Rect { x: 8, y: 750 + 8, w: 200 - 16, h: 250 - 16 });
        // primed is dim, and the dot needs both recording and the in line
        assert!(!overlay_geometry(narrow, None, false, false, true, "Hi", "", false).cue_card.unwrap().bright);
        assert!(overlay_geometry(narrow, None, false, false, true, "Hi", "", true).record_dot.is_none());
        assert!(overlay_geometry(narrow, None, false, true, false, "Hi", "", true).record_dot.is_some());
        // the character is uppercased and prefixed only when there is one
        assert_eq!(overlay_geometry(narrow, None, false, true, false, "Hi", "", false).cue_card.unwrap().text, "Hi");
        assert_eq!(overlay_geometry(narrow, None, false, true, false, "Hi", "ana", false).cue_card.unwrap().text, "ANA: Hi");
    }

    #[test]
    fn the_picture_fit_and_decoder_size_edges() {
        // an odd leftover is split by integer division
        let odd = Rect { x: 5, y: 7, w: 401, h: 301 };
        assert_eq!(fit_picture(2, 2, odd, true), Rect { x: 55, y: 7, w: 301, h: 301 });
        // no image: the whole bounds; not keeping the aspect: the whole bounds
        assert_eq!(fit_picture(0, 100, odd, true), odd);
        assert_eq!(fit_picture(100, 0, odd, true), odd);
        // DPI below 1 is 1; a huge DPI still stops at 1:1
        let bounds = Rect { x: 0, y: 0, w: 400, h: 300 };
        assert_eq!(decoder_size(100, 100, bounds, 0.5), Some((100, 100)));
        assert_eq!(decoder_size(100, 100, bounds, 100.0), Some((100, 100)));
        assert_eq!(decoder_size(100, 100, Rect { w: 0, ..bounds }, 1.0), None);
        // a delay with no video is still shown
        let no_video = Info::default();
        assert!(status_line(&no_video, "", 2.0, 0).starts_with("  |  Delay playback by"));
    }
}

//! The video lanes' layout and hit testing as data. Port of the non-drawing logic of
//! `src/ui/VideoTracks.{h,cpp}` (the section between the ruler and the clip tracks).
//!
//! The JUCE view, the thumbnails, the windows and the ffmpeg mux stay with the host; this module has
//! the lane geometry, the hit parts, the track names / colours and the export-file choice.

use lynx_core::song::video::{VideoClip, VideoTrack};

pub const TIMECODE_HEIGHT: i32 = 16;
pub const DEFAULT_LANE_HEIGHT: i32 = 60;
pub const DIVIDER_HEIGHT: i32 = 5;

/// The track's lane height (its own, or the default).
pub fn lane_height(tracks: &[VideoTrack], track: i32) -> i32 {
    if track < 0 || track as usize >= tracks.len() {
        return DEFAULT_LANE_HEIGHT;
    }
    let h = tracks[track as usize].height;
    if h > 0 {
        h
    } else {
        DEFAULT_LANE_HEIGHT
    }
}

/// The lane's top: the timecode row when shown, then the lanes above it.
pub fn lane_top(tracks: &[VideoTrack], track: i32, show_timecode: bool) -> i32 {
    let mut y = if show_timecode { TIMECODE_HEIGHT } else { 0 };
    for i in 0..track.max(0) {
        y += lane_height(tracks, i);
    }
    y
}

/// The section's natural height (0 without video tracks).
pub fn content_height(tracks: &[VideoTrack], show_timecode: bool) -> i32 {
    if tracks.is_empty() {
        return 0;
    }
    let mut h = DIVIDER_HEIGHT + if show_timecode { TIMECODE_HEIGHT } else { 0 };
    for t in tracks {
        h += if t.height > 0 { t.height } else { DEFAULT_LANE_HEIGHT };
    }
    h
}

/// The header's name: the track's own, or "Video N".
pub fn track_name(tracks: &[VideoTrack], track: i32) -> String {
    match tracks.get(track.max(0) as usize) {
        Some(t) if !t.name.is_empty() => t.name.clone(),
        _ => format!("Video {}", track + 1),
    }
}

/// The header's colour (a steel blue by default: video, apart from the audio clips).
pub fn track_colour(tracks: &[VideoTrack], track: i32) -> u32 {
    match tracks.get(track.max(0) as usize) {
        Some(t) if t.colour != 0 => t.colour,
        _ => 0xff4f_7a8f,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub track: i32,
    pub clip: i32,
    pub part: Part,
}

/// What a mouse position is over. `x_of` maps a song time to x (the Playlist's zoom and the tempo map).
pub fn hit_at(
    p: (i32, i32),
    tracks: &[VideoTrack],
    show_timecode: bool,
    view_height: i32,
    header_width: i32,
    x_of: impl Fn(f64) -> i32,
) -> Hit {
    let mut h = Hit { track: -1, clip: -1, part: Part::None };
    if p.1 >= view_height - DIVIDER_HEIGHT {
        h.part = Part::Divider;
        return h;
    }
    if show_timecode && p.1 < TIMECODE_HEIGHT {
        h.part = if p.0 >= header_width { Part::Timecode } else { Part::None };
        return h;
    }
    for t in 0..tracks.len() as i32 {
        let top = lane_top(tracks, t, show_timecode);
        if p.1 >= top && p.1 < top + lane_height(tracks, t) {
            h.track = t;
            if p.0 < header_width {
                h.part = if p.0 < 18 { Part::Mute } else { Part::Header };
                return h;
            }
            let clips = &tracks[t as usize].clips;
            for c in (0..clips.len() as i32).rev() {
                let x0 = x_of(clips[c as usize].start);
                let x1 = x_of(clips[c as usize].end());
                if p.0 >= x0 - 1 && p.0 <= x1 + 1 {
                    h.clip = c;
                    let edge = ((x1 - x0) / 4).clamp(2, 6);
                    h.part = if p.0 <= x0 + edge {
                        Part::Head
                    } else if p.0 >= x1 - edge {
                        Part::Tail
                    } else {
                        Part::Body
                    };
                    return h;
                }
            }
            h.part = Part::None;
            return h;
        }
    }
    h
}

/// The first clip of the first unmuted track (what the export takes).
pub fn export_clip(tracks: &[VideoTrack]) -> Option<&VideoClip> {
    tracks.iter().find(|t| !t.muted && !t.clips.is_empty()).and_then(|t| t.clips.first())
}

pub fn has_video(tracks: &[VideoTrack]) -> bool {
    export_clip(tracks).is_some()
}

fn with_extension(path: &str, ext: &str) -> String {
    let slash = path.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    match path[slash..].rfind('.') {
        Some(dot) => format!("{}{}", &path[..slash + dot], ext),
        None => format!("{path}{ext}"),
    }
}

fn without_extension(path: &str) -> &str {
    let slash = path.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    match path[slash..].rfind('.') {
        Some(dot) => &path[..slash + dot],
        None => path,
    }
}

/// The video file next to an exported audio file (the video's own container when stream copy keeps
/// it: mov / mkv / m4v / mp4).
pub fn video_file_for(audio: &str, source: Option<&str>) -> String {
    let mut ext = ".mp4";
    if let Some(source) = source {
        let e = source.rsplit('.').next().unwrap_or("").to_lowercase();
        let e = format!(".{e}");
        if [".mov", ".mkv", ".m4v", ".mp4"].contains(&e.as_str()) {
            ext = match e.as_str() {
                ".mov" => ".mov",
                ".mkv" => ".mkv",
                ".m4v" => ".m4v",
                _ => ".mp4",
            };
        }
    }
    let f = with_extension(audio, ext);
    if f == audio {
        format!("{} (video){ext}", without_extension(audio))
    } else {
        f
    }
}

/// The lane heights the header menu offers, in pixels.
pub const LANE_HEIGHTS: [i32; 4] = [36, 60, 90, 140];

/// The file extensions the lanes accept as video (lowercase, no dot).
pub const VIDEO_EXTENSIONS: [&str; 18] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mxf", "mpg", "mpeg", "m2v", "ts", "m2ts", "mts",
    "3gp", "flv", "dv", "ogv",
];

pub fn is_video_file(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    VIDEO_EXTENSIONS.contains(&ext.as_str())
}

/// What a drag on the lanes does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drag {
    #[default]
    None,
    Move,
    Head,
    Tail,
    Divider,
}

/// The mouse cursor over a part (`mouseMove`'s switch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Normal,
    LeftRightResize,
    UpDownResize,
    DraggingHand,
}

pub fn cursor_for(part: Part) -> Cursor {
    match part {
        Part::Head | Part::Tail => Cursor::LeftRightResize,
        Part::Divider => Cursor::UpDownResize,
        Part::Body => Cursor::DraggingHand,
        _ => Cursor::Normal,
    }
}

/// What a mouse press on the lanes means (`mouseDown`'s decision tree).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseAction {
    None,
    BeginDividerDrag { start_height: i32 },
    /// Click on the timecode row: the play position at `x` (the host seeks).
    SeekAtX,
    ToggleMute(i32),
    HeaderMenu(i32),
    DeleteClip { track: i32, clip: i32 },
    Menu(Hit),
    BeginDrag { drag: Drag, track: i32, clip: i32, grab_offset: f64 },
}

/// `mouseDown`: `popup`/`shift` are the event's modifiers, `clip_start_x` the pixel x of the hit
/// clip's start, `seconds_at` the song time at the press.
#[allow(clippy::too_many_arguments)]
pub fn mouse_down(
    hit: Hit,
    p: (i32, i32),
    popup: bool,
    shift: bool,
    view_height: i32,
    clip_start_x: Option<i32>,
    lane_top: i32,
    seconds_at: f64,
    clip_start: f64,
) -> MouseAction {
    match hit.part {
        Part::Divider => return MouseAction::BeginDividerDrag { start_height: view_height },
        Part::Timecode => return MouseAction::SeekAtX,
        Part::Mute if !popup => return MouseAction::ToggleMute(hit.track),
        Part::Header | Part::Mute => return MouseAction::HeaderMenu(hit.track),
        _ => {}
    }
    if hit.track < 0 {
        return MouseAction::None;
    }
    if popup {
        if hit.clip >= 0 && !shift {
            return MouseAction::DeleteClip { track: hit.track, clip: hit.clip };
        }
        return MouseAction::Menu(hit);
    }
    if hit.clip < 0 {
        return MouseAction::None;
    }
    // the title bar's menu icon (left 12 px, top 15 px, not on the head)
    if let Some(x0) = clip_start_x {
        if p.0 < x0 + 12 && p.1 < lane_top + 15 && hit.part != Part::Head {
            return MouseAction::Menu(hit);
        }
    }
    let drag = match hit.part {
        Part::Head => Drag::Head,
        Part::Tail => Drag::Tail,
        _ => Drag::Move,
    };
    MouseAction::BeginDrag { drag, track: hit.track, clip: hit.clip, grab_offset: seconds_at - clip_start }
}

/// An in-flight drag (`mouseDrag`): where the edit goes, already snapped unless Alt is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragEdit {
    Divider(i32),
    MoveClip { at: f64 },
    TrimStart { at: f64 },
    TrimEnd { at: f64 },
    None,
}

pub fn drag_edit(
    drag: Drag,
    seconds_at: f64,
    delta_y: i32,
    start_height: i32,
    grab_offset: f64,
    alt: bool,
    snap: impl Fn(f64) -> f64,
) -> DragEdit {
    match drag {
        Drag::None => DragEdit::None,
        Drag::Divider => DragEdit::Divider(start_height + delta_y),
        _ => {
            let mut at = seconds_at;
            if drag == Drag::Move {
                at -= grab_offset;
            }
            if !alt {
                at = snap(at.max(0.0));
            }
            match drag {
                Drag::Move => DragEdit::MoveClip { at },
                Drag::Head => DragEdit::TrimStart { at },
                _ => DragEdit::TrimEnd { at },
            }
        }
    }
}

/// What a double-click on the lanes means (`mouseDoubleClick`): fit the lanes / header menu /
/// the track's video window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleClick {
    None,
    FitHeight,
    HeaderMenu(i32),
    OpenWindow(i32),
}

pub fn double_click(hit: Hit) -> DoubleClick {
    match hit.part {
        Part::Divider => DoubleClick::FitHeight,
        Part::Header => DoubleClick::HeaderMenu(hit.track),
        _ if hit.track >= 0 => DoubleClick::OpenWindow(hit.track),
        _ => DoubleClick::None,
    }
}

/// Dropped files (`filesDropped`): the video files in order, the first on the hit track and the
/// rest where there is room (-1). `seconds_at` is the host's song time at the drop point.
pub fn drop_imports<'a>(files: impl IntoIterator<Item = &'a str>, hit_track: i32) -> Vec<(&'a str, i32)> {
    let mut out = Vec::new();
    for f in files {
        if is_video_file(f) {
            let track = if out.is_empty() { hit_track } else { -1 };
            out.push((f, track));
        }
    }
    out
}

/// One menu entry as data (the header / lane menus): what it says, whether it ticks, what it does.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    /// A section header (the clip's file name): shown, never runs.
    Label,
    RenameAndColour,
    ToggleMute,
    OpenWindow,
    SetHeight(i32),
    AddTrack,
    DeleteTrack,
    SplitAtPlayhead,
    MoveStartToPlayhead,
    ClipStartTimecode,
    ExtractAudio,
    DeleteClip,
    ImportVideo,
    SetFrameRate(lynx_core::videotime::Rate),
    StartTimecode,
    ToggleTimecodeRuler,
    ToggleBurnIn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub action: MenuAction,
    pub ticked: bool,
    pub enabled: bool,
}

fn entry(label: &str, action: MenuAction) -> MenuEntry {
    MenuEntry { label: label.into(), action, ticked: false, enabled: true }
}

/// The header menu (`showHeaderMenu`).
pub fn header_menu(tracks: &[VideoTrack], track: i32) -> Vec<MenuEntry> {
    if track < 0 || track as usize >= tracks.len() {
        return Vec::new();
    }
    let t = &tracks[track as usize];
    let mut out = vec![
        entry("Rename and color...", MenuAction::RenameAndColour),
        MenuEntry { label: "Mute".into(), action: MenuAction::ToggleMute, ticked: t.muted, enabled: true },
        entry("Open the video window", MenuAction::OpenWindow),
    ];
    for px in LANE_HEIGHTS {
        out.push(MenuEntry {
            label: format!("{px} px"),
            action: MenuAction::SetHeight(px),
            ticked: lane_height(tracks, track) == px,
            enabled: true,
        });
    }
    out.push(entry("Add a video track", MenuAction::AddTrack));
    out.push(entry("Delete this video track", MenuAction::DeleteTrack));
    out
}

/// The lane menu (`showMenu`): the clip items when a clip is hit, then import / track / window,
/// every frame rate, and the timecode toggles.
pub fn lane_menu(
    hit: Hit,
    clip_file_name: &str,
    rate: lynx_core::videotime::Rate,
    show_timecode: bool,
    burn_in: bool,
) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    if hit.track >= 0 && hit.clip >= 0 {
        out.push(MenuEntry { label: clip_file_name.into(), action: MenuAction::Label, ticked: false, enabled: false });
        out.push(entry("Split at the play position", MenuAction::SplitAtPlayhead));
        out.push(entry("Move the clip's start to the play position", MenuAction::MoveStartToPlayhead));
        out.push(entry("Clip start timecode...", MenuAction::ClipStartTimecode));
        out.push(entry("Extract the sound to an audio clip", MenuAction::ExtractAudio));
        out.push(entry("Delete", MenuAction::DeleteClip));
    }
    out.push(entry("Import video file...", MenuAction::ImportVideo));
    out.push(entry("Add a video track", MenuAction::AddTrack));
    if hit.track >= 0 {
        out.push(entry("Open the video window", MenuAction::OpenWindow));
    }
    for i in 0..lynx_core::videotime::RATE_COUNT as i32 {
        let r = lynx_core::videotime::rate_at(i);
        out.push(MenuEntry {
            label: lynx_core::videotime::rate_name(&r),
            action: MenuAction::SetFrameRate(r),
            ticked: rate == r,
            enabled: true,
        });
    }
    out.push(entry("Start timecode...", MenuAction::StartTimecode));
    out.push(MenuEntry { label: "Timecode ruler".into(), action: MenuAction::ToggleTimecodeRuler, ticked: show_timecode, enabled: true });
    out.push(MenuEntry { label: "Burn-in timecode".into(), action: MenuAction::ToggleBurnIn, ticked: burn_in, enabled: true });
    out
}

/// A hover hint (`hintAt`) as data: the text and the side text (track name / clip timecode).
#[derive(Clone, Debug, PartialEq)]
pub struct HintData {
    pub text: &'static str,
    pub side: String,
}

pub fn hint_for(hit: Hit, tracks: &[VideoTrack], clip_timecode: Option<&str>) -> Option<HintData> {
    let side = |s: String| s;
    match hit.part {
        Part::Divider => Some(HintData { text: "Video tracks: drag to resize, double-click to fit the tracks", side: String::new() }),
        Part::Timecode => Some(HintData {
            text: "Timecode (click sets the play position, right-click the lane for the frame rate and the start timecode)",
            side: String::new(),
        }),
        Part::Mute => Some(HintData { text: "Mute the video track", side: String::new() }),
        Part::Header => Some(HintData {
            text: "Video track: double-click or right-click for its menu",
            side: side(track_name(tracks, hit.track)),
        }),
        Part::Head | Part::Tail => Some(HintData {
            text: "Drag to trim the video clip (Alt: off the frame grid)",
            side: String::new(),
        }),
        Part::Body => Some(HintData {
            text: "Video clip: drag to move (Alt: off the frame grid), double-click opens the video window, right-click deletes, Shift+right-click for its menu",
            side: clip_timecode.unwrap_or_default().into(),
        }),
        Part::None if hit.track >= 0 => Some(HintData {
            text: "Video track: drop video files here, double-click opens the video window, right-click for the menu",
            side: side(track_name(tracks, hit.track)),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::video::VideoClip;

    fn track(name: &str, height: i32, clips: Vec<VideoClip>) -> VideoTrack {
        VideoTrack { name: name.into(), height, clips, ..Default::default() }
    }
    fn clip(start: f64, length: f64) -> VideoClip {
        VideoClip { start, length, ..Default::default() }
    }

    #[test]
    fn lane_geometry() {
        let tracks = vec![track("", 0, vec![]), track("b", 30, vec![])];
        assert_eq!(content_height(&[], true), 0);
        assert_eq!(content_height(&tracks, true), DIVIDER_HEIGHT + TIMECODE_HEIGHT + DEFAULT_LANE_HEIGHT + 30);
        assert_eq!(content_height(&tracks, false), DIVIDER_HEIGHT + DEFAULT_LANE_HEIGHT + 30);
        assert_eq!(lane_height(&tracks, 0), DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_height(&tracks, 1), 30);
        assert_eq!(lane_height(&tracks, 9), DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_top(&tracks, 0, true), TIMECODE_HEIGHT);
        assert_eq!(lane_top(&tracks, 1, true), TIMECODE_HEIGHT + DEFAULT_LANE_HEIGHT);
        assert_eq!(lane_top(&tracks, 1, false), DEFAULT_LANE_HEIGHT);
        assert_eq!(track_name(&tracks, 0), "Video 1");
        assert_eq!(track_name(&tracks, 1), "b");
        assert_eq!(track_colour(&tracks, 0), 0xff4f7a8f);
    }

    #[test]
    fn hit_parts() {
        let tracks = vec![track("a", 60, vec![clip(10.0, 10.0)])];
        // x = 10 px per second
        let x_of = |s: f64| (s * 10.0) as i32;
        let h = hit_at((5, 20), &tracks, true, 200, 100, x_of);
        assert_eq!((h.track, h.clip, h.part), (0, -1, Part::Mute));
        let h = hit_at((50, 20), &tracks, true, 200, 100, x_of);
        assert_eq!(h.part, Part::Header);
        // a clip 100..200: the edges are 6 px, the middle is the body
        assert_eq!(hit_at((101, 20), &tracks, true, 200, 100, x_of).part, Part::Head);
        assert_eq!(hit_at((150, 20), &tracks, true, 200, 100, x_of).part, Part::Body);
        assert_eq!(hit_at((199, 20), &tracks, true, 200, 100, x_of).part, Part::Tail);
        assert_eq!(hit_at((250, 20), &tracks, true, 200, 100, x_of).part, Part::None);
        assert_eq!(hit_at((5, 5), &tracks, true, 200, 100, x_of).part, Part::None);
        assert_eq!(hit_at((105, 5), &tracks, true, 200, 100, x_of).part, Part::Timecode);
        assert_eq!(hit_at((5, 198), &tracks, true, 200, 100, x_of).part, Part::Divider);
    }

    #[test]
    fn export_choice_and_file_name() {
        let mut tracks = vec![track("a", 0, vec![])];
        assert!(!has_video(&tracks));
        tracks.push(track("b", 0, vec![clip(0.0, 1.0)]));
        assert!(has_video(&tracks));
        assert!(export_clip(&tracks).is_some());
        tracks[1].muted = true;
        assert!(!has_video(&tracks));
        assert_eq!(video_file_for("mix.wav", Some("/v/a.mov")), "mix.mov");
        assert_eq!(video_file_for("mix.wav", Some("/v/a.mkv")), "mix.mkv");
        assert_eq!(video_file_for("mix.wav", Some("/v/a.avi")), "mix.mp4");
        assert_eq!(video_file_for("mix.mp4", Some("/v/a.mp4")), "mix (video).mp4");
        assert_eq!(video_file_for("noext", None), "noext.mp4");
    }

    fn hit(track: i32, clip: i32, part: Part) -> Hit {
        Hit { track, clip, part }
    }

    #[test]
    fn mouse_press_decisions_match_the_lanes() {
        assert_eq!(
            mouse_down(hit(-1, -1, Part::Divider), (0, 0), false, false, 200, None, 0, 0.0, 0.0),
            MouseAction::BeginDividerDrag { start_height: 200 }
        );
        assert_eq!(mouse_down(hit(-1, -1, Part::Timecode), (0, 0), false, false, 200, None, 0, 0.0, 0.0), MouseAction::SeekAtX);
        assert_eq!(mouse_down(hit(1, -1, Part::Mute), (0, 0), false, false, 200, None, 0, 0.0, 0.0), MouseAction::ToggleMute(1));
        assert_eq!(mouse_down(hit(1, -1, Part::Mute), (0, 0), true, false, 200, None, 0, 0.0, 0.0), MouseAction::HeaderMenu(1));
        // right click deletes the clip; Shift+right-click opens its menu
        assert_eq!(
            mouse_down(hit(0, 2, Part::Body), (150, 20), true, false, 200, Some(100), 16, 1.0, 0.0),
            MouseAction::DeleteClip { track: 0, clip: 2 }
        );
        assert_eq!(
            mouse_down(hit(0, 2, Part::Body), (150, 20), true, true, 200, Some(100), 16, 1.0, 0.0),
            MouseAction::Menu(hit(0, 2, Part::Body))
        );
        // the title-bar icon (left 12 px, top 15 px) opens the menu, except on the head
        assert_eq!(
            mouse_down(hit(0, 0, Part::Body), (105, 20), false, false, 200, Some(100), 16, 3.0, 2.0),
            MouseAction::Menu(hit(0, 0, Part::Body))
        );
        // a plain press begins a drag with the grab offset
        assert_eq!(
            mouse_down(hit(0, 0, Part::Head), (101, 20), false, false, 200, Some(100), 16, 2.5, 2.0),
            MouseAction::BeginDrag { drag: Drag::Head, track: 0, clip: 0, grab_offset: 0.5 }
        );
        assert_eq!(mouse_down(hit(-1, -1, Part::None), (0, 0), false, false, 200, None, 0, 0.0, 0.0), MouseAction::None);
    }

    #[test]
    fn drags_snap_unless_alt_and_the_divider_resizes() {
        let snap = |t: f64| (t * 25.0).round() / 25.0;
        assert_eq!(drag_edit(Drag::Move, 5.01, 0, 0, 1.0, false, snap), DragEdit::MoveClip { at: 4.0 });
        assert_eq!(drag_edit(Drag::Move, 5.01, 0, 0, 1.0, true, snap), DragEdit::MoveClip { at: 5.01 - 1.0 });
        assert_eq!(drag_edit(Drag::Head, 2.01, 0, 0, 0.0, false, snap), DragEdit::TrimStart { at: 2.0 });
        assert_eq!(drag_edit(Drag::Divider, 0.0, 30, 120, 0.0, false, snap), DragEdit::Divider(150));
        assert_eq!(drag_edit(Drag::None, 0.0, 0, 0, 0.0, false, snap), DragEdit::None);
        assert_eq!(cursor_for(Part::Head), Cursor::LeftRightResize);
        assert_eq!(cursor_for(Part::Divider), Cursor::UpDownResize);
        assert_eq!(cursor_for(Part::Body), Cursor::DraggingHand);
        assert_eq!(cursor_for(Part::Header), Cursor::Normal);
    }

    #[test]
    fn double_click_and_drops() {
        assert_eq!(double_click(hit(-1, -1, Part::Divider)), DoubleClick::FitHeight);
        assert_eq!(double_click(hit(2, -1, Part::Header)), DoubleClick::HeaderMenu(2));
        assert_eq!(double_click(hit(2, 0, Part::Body)), DoubleClick::OpenWindow(2));
        assert_eq!(double_click(hit(-1, -1, Part::None)), DoubleClick::None);
        assert!(is_video_file("/v/A.MP4") && is_video_file("b.mkv") && !is_video_file("c.wav"));
        let drops = drop_imports(["a.mp4", "b.txt", "c.mov"], 1);
        assert_eq!(drops, vec![("a.mp4", 1), ("c.mov", -1)]);
    }

    #[test]
    fn menus_and_hints_as_data() {
        let mut t = track("hero", 60, vec![clip(0.0, 1.0)]);
        t.muted = true;
        let tracks = vec![t];
        let menu = header_menu(&tracks, 0);
        assert_eq!(menu[0].action, MenuAction::RenameAndColour);
        assert!(menu.iter().find(|e| e.action == MenuAction::ToggleMute).unwrap().ticked);
        assert!(menu.iter().find(|e| e.action == MenuAction::SetHeight(60)).unwrap().ticked);
        assert!(menu.iter().find(|e| e.action == MenuAction::SetHeight(36)).unwrap().ticked == false);
        assert_eq!(menu.last().unwrap().action, MenuAction::DeleteTrack);
        assert!(header_menu(&tracks, 9).is_empty());

        let rate = lynx_core::videotime::rate_at(2);
        let menu = lane_menu(hit(0, 0, Part::Body), "clip.mp4", rate, true, false);
        assert_eq!(menu[0].label, "clip.mp4");
        assert_eq!(menu[0].action, MenuAction::Label);
        assert!(!menu[0].enabled);
        assert!(menu.iter().any(|e| e.action == MenuAction::SplitAtPlayhead));
        let ticked_rates: Vec<_> = menu.iter().filter(|e| e.ticked && matches!(e.action, MenuAction::SetFrameRate(_))).collect();
        assert_eq!(ticked_rates.len(), 1);
        assert!(menu.iter().find(|e| e.action == MenuAction::ToggleTimecodeRuler).unwrap().ticked);
        assert!(!menu.iter().find(|e| e.action == MenuAction::ToggleBurnIn).unwrap().ticked);
        // no clip hit: no clip items
        let menu = lane_menu(hit(0, -1, Part::None), "", rate, false, false);
        assert!(!menu.iter().any(|e| e.action == MenuAction::SplitAtPlayhead));
        assert!(menu.iter().any(|e| e.action == MenuAction::OpenWindow));

        assert_eq!(hint_for(hit(0, -1, Part::Header), &tracks, None).unwrap().side, "hero");
        assert_eq!(hint_for(hit(0, 0, Part::Body), &tracks, Some("01:00:00:00")).unwrap().side, "01:00:00:00");
        assert!(hint_for(hit(-1, -1, Part::None), &tracks, None).is_none());
        assert!(hint_for(hit(0, -1, Part::None), &tracks, None).unwrap().text.contains("drop video files"));
    }
}

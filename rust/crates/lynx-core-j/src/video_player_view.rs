//! The Video Player editor's model. Port of the non-widget logic of `src/ui/VideoPlayerView.{h,cpp}`:
//! the time box parsing, the transport / range edits, the seek and the frame size.
//!
//! The JUCE widgets, the detachable window and the ffmpeg services stay with the host.

use crate::video_player::{time_display, time_display_fps, Clock, Info, Settings, UNITS_PER_SECOND};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::project::PlayMode;

/// Seconds of FL's 100 ns units.
pub fn seconds(units: i64) -> f64 {
    units as f64 / UNITS_PER_SECOND as f64
}

/// FL's 100 ns units of seconds (never negative).
pub fn units(s: f64) -> i64 {
    (s.max(0.0) * UNITS_PER_SECOND as f64).round() as i64
}

/// The frames-per-second the time box takes for a display mode (its fractional part is frames).
pub fn typing_fps(mode: i32, video_fps: f64) -> i32 {
    match mode {
        time_display::SMPTE23976 | time_display::SMPTE24 => 24,
        time_display::SMPTE25 => 25,
        time_display::SMPTE2997DROP | time_display::SMPTE30 => 30,
        time_display::SMPTEAUTO => (video_fps.round() as i32).max(1),
        time_display::HMS => 1,
        _ => (time_display_fps(mode, video_fps).round() as i32).max(1),
    }
}

// JUCE's StringArray::fromTokens (empty tokens dropped).
fn tokens(s: &str, break_chars: &[char]) -> Vec<String> {
    s.split(|c| break_chars.contains(&c)).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

fn large_int(s: &str) -> i64 {
    s.bytes().fold(0i64, |v, c| v.saturating_mul(10).saturating_add((c - b'0') as i64))
}

/// FL's time box: "H:M:S:MS" (or frames in the SMPTE modes), 1 to 4 parts, a leading minus.
/// `None`: not a time.
pub fn parse_time(typed: &str, mode: i32, video_fps: f64) -> Option<f64> {
    let negative = typed.contains('-');
    let cleaned: String = typed.trim().chars().filter(|&c| c != '-').collect();
    let parts = tokens(&cleaned, &[':']);
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    for p in &parts {
        let p = p.trim();
        if p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
    }
    let frames = mode != time_display::HMS;
    let fps = typing_fps(mode, video_fps) as i64;
    let last = |p: &str| -> f64 {
        let v = large_int(p.trim());
        if frames {
            // JUCE: roundToInt ((double) ((v % fps) * 1000) / fps)
            ((((v % fps) * 1000) as f64) / fps as f64).round()
        } else {
            v as f64
        }
    };
    let (h, m, sec, ms) = match parts.len() {
        1 => (0.0, 0.0, large_int(parts[0].trim()) as f64, 0.0),
        2 => (0.0, 0.0, large_int(parts[0].trim()) as f64, last(&parts[1])),
        3 => (0.0, large_int(parts[0].trim()) as f64, large_int(parts[1].trim()) as f64, last(&parts[2])),
        _ => (
            large_int(parts[0].trim()) as f64,
            large_int(parts[1].trim()) as f64,
            large_int(parts[2].trim()) as f64,
            last(&parts[3]),
        ),
    };
    let t = ((h * 60.0 + m) * 60.0 + sec) + ms / 1000.0;
    Some(if negative { -t } else { t })
}

/// Where the editor's transport has to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransportAction {
    EnginePlay,
    EngineStop,
    OwnPlay(f64),
    OwnPause,
    OwnStop,
    None,
}

/// A key by its arrow role (`keyPressed` handles only left and right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowKey {
    Left,
    Right,
    Other,
}

/// What a seek has to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeekAction {
    SongTicks(f64),
    OwnPlay { seconds: f64, then_pause: bool },
    None,
}

/// The editor's state (the widgets read and write it).
#[derive(Clone, Debug)]
pub struct EditorModel {
    pub settings: Settings,
    pub info: Info,
    pub now_time: f64,
}

impl Default for EditorModel {
    fn default() -> Self {
        Self { settings: Settings::default(), info: Info::default(), now_time: 0.0 }
    }
}

impl EditorModel {
    /// The end of what plays: the set end, or the video's.
    pub fn end_time(&self) -> f64 {
        if self.settings.end > 0 {
            seconds(self.settings.end)
        } else {
            self.info.duration
        }
    }

    /// The time the picture shows (the start before the video begins).
    pub fn shown_time(&self) -> f64 {
        let t = if self.now_time < 0.0 { seconds(self.settings.start) } else { self.now_time };
        t.max(0.0)
    }

    /// Whether the decoder should be asked for the frame now.
    pub fn should_request(&self, moving: bool) -> bool {
        self.info.has_video
            && moving
            && self.now_time >= 0.0
            && (self.settings.looping || self.now_time < self.end_time() - 1e-3)
    }

    /// The timer: the video's time (the song's clock when slaved, the player's otherwise) and
    /// whether the picture moves. Returns that "moving".
    pub fn tick(&mut self, song_seconds: f64, song_playing: bool, player: Option<(f64, bool)>) -> bool {
        if self.settings.slave {
            self.now_time = Clock::video_time(song_seconds, &self.settings, self.info.duration);
            song_playing
        } else if let Some((time, running)) = player {
            self.now_time = time;
            running
        } else {
            false
        }
    }

    /// The seek of the time slider / the current-time box.
    pub fn seek(&mut self, t: f64, bpm: f64, ppq: f64, player_running: bool) -> SeekAction {
        let t = t.clamp(0.0, self.info.duration.max(0.0));
        if self.settings.slave {
            let song = t - seconds(self.settings.start) + seconds(self.settings.delay);
            let ticks = song.max(0.0) * bpm.max(1.0) / 60.0 * ppq;
            self.now_time = t;
            SeekAction::SongTicks(ticks)
        } else {
            self.now_time = t;
            SeekAction::OwnPlay { seconds: t, then_pause: !player_running }
        }
    }

    pub fn play_pause(&self, song_playing: bool, player_running: bool) -> TransportAction {
        if self.settings.slave {
            if song_playing {
                TransportAction::EngineStop
            } else {
                TransportAction::EnginePlay
            }
        } else if player_running {
            TransportAction::OwnPause
        } else {
            let from = if self.now_time >= self.end_time() - 1e-3 {
                seconds(self.settings.start)
            } else {
                self.now_time.max(seconds(self.settings.start))
            };
            TransportAction::OwnPlay(from)
        }
    }

    /// One frame at the video's rate (30 fps when the reported rate is not above 1), the step of
    /// the left/right arrow keys (`keyPressed`).
    pub fn frame_step(&self) -> f64 {
        1.0 / if self.info.fps > 1.0 { self.info.fps } else { 30.0 }
    }

    /// The left/right arrow keys: one frame back (never before 0) or forward, through the same
    /// clamped seek as the slider. `None` for any other key (the C++ does not handle it, and
    /// the model does not move).
    pub fn key_seek(&mut self, key: ArrowKey, bpm: f64, ppq: f64, player_running: bool) -> Option<SeekAction> {
        let frame = self.frame_step();
        let t = match key {
            ArrowKey::Left => (self.now_time - frame).max(0.0),
            ArrowKey::Right => self.now_time + frame,
            ArrowKey::Other => return None,
        };
        Some(self.seek(t, bpm, ppq, player_running))
    }

    pub fn stop_playback(&self) -> TransportAction {
        if self.settings.slave {
            TransportAction::EngineStop
        } else {
            TransportAction::OwnStop
        }
    }

    /// Set current position as start (or end) time.
    pub fn set_range(&mut self, is_start: bool, t: f64) {
        if is_start {
            self.settings.start = units(t);
            if self.settings.end > 0 && self.settings.end < self.settings.start {
                self.settings.end = self.settings.start;
            }
        } else {
            self.settings.end = units(t.min(self.info.duration));
            if self.settings.end < self.settings.start {
                self.settings.start = self.settings.end;
            }
        }
    }

    /// The decoder's size for a surface: the video scaled to fit (never up), at the display's DPI.
    pub fn size_for(&self, width: i32, height: i32, dpi: f64) -> Option<(i32, i32)> {
        if !self.info.has_video || width <= 0 || height <= 0 || self.info.width <= 0 || self.info.height <= 0 {
            return None;
        }
        let scale = 1.0f64.min(
            (width as f64 / self.info.width as f64).min(height as f64 / self.info.height as f64),
        );
        let s = 1.0f64.min(scale * dpi.max(1.0));
        Some(((self.info.width as f64 * s).round() as i32, (self.info.height as f64 * s).round() as i32))
    }
}

/// The panel's height in pixels (`resized`).
pub const PANEL_HEIGHT: i32 = 102;

/// One rectangle of the editor, as data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    fn remove_left(&mut self, w: i32) -> Rect {
        let r = Rect::new(self.x, self.y, w, self.h);
        self.x += w;
        self.w -= w;
        r
    }
    fn remove_right(&mut self, w: i32) -> Rect {
        self.w -= w;
        Rect::new(self.x + self.w, self.y, w, self.h)
    }
    fn remove_top(&mut self, h: i32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h);
        self.y += h;
        self.h -= h;
        r
    }
    fn centred(&self, w: i32, h: i32) -> Rect {
        Rect::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
    fn reduced(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w - 2 * dx, self.h - 2 * dy)
    }
}

/// Every widget's rectangle (`VideoPlayerEditor::resized`): the surface, the panel and its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelLayout {
    pub surface: Rect,
    pub panel: Rect,
    pub load: Rect,
    pub options: Rect,
    pub slave: Rect,
    pub loop_button: Rect,
    pub play: Rect,
    pub stop: Rect,
    pub detach: Rect,
    pub sound: Rect,
    pub volume: Rect,
    pub start_label: Rect,
    pub set_start: Rect,
    pub now_label: Rect,
    pub end_label: Rect,
    pub set_end: Rect,
    pub rail: Rect,
}

pub fn panel_layout(width: i32, height: i32, dock: bool) -> PanelLayout {
    let panel = Rect::new(0, height - PANEL_HEIGHT, width, PANEL_HEIGHT);
    // docked: below the video; else over the video's bottom
    let surface = if dock { Rect::new(0, 0, width, height - PANEL_HEIGHT) } else { Rect::new(0, 0, width, height) };
    let mut p = panel.reduced(10, 6);
    let mut row1 = p.remove_top(32);
    let load = row1.remove_left(32);
    row1.remove_left(4);
    let options = row1.remove_left(18).centred(18, 22);
    row1.remove_left(52);
    let slave = row1.remove_left(26).centred(26, 26);
    row1.remove_left(8);
    let loop_button = row1.remove_left(32).centred(32, 28);
    let play = row1.remove_left(32).centred(32, 28);
    let stop = row1.remove_left(32).centred(32, 28);
    let detach = row1.remove_right(20).centred(20, 20);
    row1.remove_right(6);
    let sound = row1.remove_right(22).centred(22, 22);
    row1.remove_right(2);
    let volume = row1.remove_right(30).centred(30, 30);
    p.remove_top(4);
    let mut row2 = p.remove_top(26);
    let time_width = (row2.w / 3 - 20).min(130);
    let start_label = row2.remove_left(time_width);
    let set_start = row2.remove_left(18).centred(16, 16);
    let end_label = row2.remove_right(time_width);
    let set_end = row2.remove_right(18).centred(16, 16);
    let now_label = row2.reduced(4, 0);
    p.remove_top(2);
    let rail = p.remove_top(24);
    PanelLayout {
        surface,
        panel,
        load,
        options,
        slave,
        loop_button,
        play,
        stop,
        detach,
        sound,
        volume,
        start_label,
        set_start,
        now_label,
        end_label,
        set_end,
        rail,
    }
}

/// The detached window's opening size: the video scaled to fit 960x540, never up.
pub fn detached_size(info: &Info) -> (i32, i32) {
    let w = if info.width > 0 { info.width } else { 640 };
    let h = if info.height > 0 { info.height } else { 360 };
    let scale = 1.0f64.min((960.0 / w as f64).min(540.0 / h as f64));
    ((w as f64 * scale).round() as i32, (h as f64 * scale).round() as i32)
}

impl EditorModel {
    /// Left/right arrow: one frame back / forward (`keyPressed`).
    pub fn frame_seek(&mut self, dir: i32, bpm: f64, ppq: f64, player_running: bool) -> SeekAction {
        let frame = 1.0 / if self.info.fps > 1.0 { self.info.fps } else { 30.0 };
        let t = if dir < 0 { (self.now_time - frame).max(0.0) } else { self.now_time + frame };
        self.seek(t, bpm, ppq, player_running)
    }

    /// The rail's press/drag (`TimeRail::seekAt`): 10 px inset each side, clamped to the video.
    pub fn rail_seek_at(&self, px: i32, width: i32) -> Option<f64> {
        if self.info.duration <= 0.0 {
            return None;
        }
        let rail_w = (width - 20).max(1) as f64;
        Some(((px - 10) as f64 / rail_w * self.info.duration).clamp(0.0, self.info.duration))
    }

    /// The rail's painted ranges in pixels: the start..end range and the knob (`TimeRail::paint`).
    pub fn rail_geometry(&self, width: i32) -> Option<(f64, f64, f64)> {
        if self.info.duration <= 0.0 {
            return None;
        }
        let rail_w = (width - 20).max(1) as f64;
        let x = |t: f64| 10.0 + (t / self.info.duration).clamp(0.0, 1.0) * rail_w;
        let end = if self.settings.end > 0 { seconds(self.settings.end) } else { self.info.duration };
        Some((x(seconds(self.settings.start)), x(end), x(self.now_time.max(0.0))))
    }

    /// Delay from the song position (the options menu's "Delay playback until the song position").
    pub fn set_delay_from_song_ticks(&mut self, ticks: f64, bpm: f64, ppq: f64) {
        self.settings.delay = units(ticks / ppq * 60.0 / bpm.max(1.0));
    }

    /// Loading a file into the settings (`load`): the range resets, the window takes its size.
    pub fn load_into(&mut self, path: &str, info: &Info) {
        self.settings.path = path.into();
        self.settings.start = 0;
        self.settings.end = 0;
        if info.has_video {
            self.settings.width = info.width;
            self.settings.height = info.height;
        }
    }
}

/// What the surface shows (`refreshControls`): the message, and whether "Locate ffmpeg..." shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceState {
    pub message: String,
    pub show_locate: bool,
}

pub fn surface_state(
    settings: &Settings,
    info: &Info,
    path: &str,
    path_exists: bool,
    can_decode: bool,
    has_ffmpeg: bool,
    native_backend: &str,
) -> SurfaceState {
    let no_decoder = !can_decode;
    let unreadable = !settings.path.is_empty() && path_exists && !info.has_video;
    let show_locate = no_decoder || (unreadable && !has_ffmpeg);
    let message = if no_decoder {
        crate::video_media::ffmpeg_install_help(false)
    } else if settings.path.is_empty() {
        "No video\nLoad a video file (or drop one here)".to_string()
    } else if !path_exists {
        format!("The video was not found:\n{path}")
    } else if unreadable {
        crate::video_media::cannot_read_message(path, native_backend, has_ffmpeg)
    } else {
        String::new()
    };
    SurfaceState { message, show_locate }
}

/// The status line (`refreshControls`): size, rate, duration, the backend, and the delay.
pub fn status_line(settings: &Settings, info: &Info, backend: &str) -> String {
    let mut s = String::new();
    if info.has_video {
        let fps = format!("{:.3}", info.fps);
        let fps = fps.trim_end_matches('0').trim_end_matches('.');
        s = format!(
            "{}x{}, {} fps, {}{}, {backend}",
            info.width,
            info.height,
            fps,
            crate::video_player::format_time(info.duration, time_display::HMS, info.fps),
            if info.has_audio { "" } else { ", no sound" }
        );
    }
    if settings.delay > 0 {
        s.push_str(&format!(
            "  |  Delay playback by {}",
            crate::video_player::format_time(seconds(settings.delay), settings.time_display, info.fps)
        ));
    }
    s
}

/// The extensions a dropped file may have (the editor accepts exactly one file).
pub const DROP_EXTENSIONS: [&str; 14] = [
    "mp4", "m4v", "mov", "avi", "mkv", "webm", "wmv", "flv", "mpg", "mpeg", "ts", "gif", "ogv", "3gp",
];

pub fn is_video_drop(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    DROP_EXTENSIONS.contains(&ext.as_str())
}

/// The one file a drop loads (`isInterestedInFileDrag` + `filesDropped`): exactly one video file.
pub fn video_drop_target<'a>(files: &[&'a str]) -> Option<&'a str> {
    match files {
        [only] if is_video_drop(only) => Some(only),
        _ => None,
    }
}

/// The load chooser (`chooseFile`): its title, the settings video's folder, and the video filter.
#[derive(Clone, Debug, PartialEq)]
pub struct ChooseFileRequest {
    pub title: &'static str,
    pub directory: String,
    pub filter: String,
}

pub fn choose_file_request(resolved_path: &str) -> ChooseFileRequest {
    let directory = match resolved_path.rfind(['/', '\\']) {
        Some(0) => resolved_path[..1].to_string(),
        Some(i) => resolved_path[..i].to_string(),
        None => String::new(),
    };
    let filter = DROP_EXTENSIONS.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
    ChooseFileRequest { title: "Load video file...", directory, filter }
}

/// The chooser's result gate (`chooseFile`'s callback): only an existing chosen file loads.
pub fn chosen_file(chosen: Option<&str>, exists_as_file: bool) -> Option<String> {
    match chosen {
        Some(path) if exists_as_file => Some(path.to_string()),
        _ => None,
    }
}

/// The ffmpeg chooser's filter (`chooseFfmpeg`): the executable on Windows, anything elsewhere.
pub fn ffmpeg_chooser_filter() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "ffmpeg.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "*"
    }
}

/// The locate-ffmpeg chooser (`chooseFfmpeg`): no starting folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocateFfmpegRequest {
    pub title: &'static str,
    pub directory: &'static str,
    pub filter: &'static str,
}

pub fn locate_ffmpeg_request() -> LocateFfmpegRequest {
    LocateFfmpegRequest { title: "Locate ffmpeg", directory: "", filter: ffmpeg_chooser_filter() }
}

/// The audio clip `addClip` / `extractAudio` puts on the Playlist: its length in ticks.
pub fn audio_clip_ticks(frames: i64, rate: f64, bpm: f64, ppq: f64) -> i64 {
    let from_frames = (frames as f64 / rate.max(1.0) * bpm.max(1.0) / 60.0 * ppq).round() as i64;
    from_frames.max((ppq / 4.0) as i64)
}

/// The song tick `delay_seconds` falls on (`addClip`).
pub fn delay_ticks(delay_seconds: f64, bpm: f64, ppq: f64) -> i64 {
    (delay_seconds * bpm.max(1.0) / 60.0 * ppq).round() as i64
}

/// The first Playlist track with no clip overlapping `start..start+len` (occupied: track, start, end).
pub fn first_free_track(occupied: &[(i32, i64, i64)], start: i64, len: i64) -> i32 {
    let mut track = 0;
    loop {
        if !occupied.iter().any(|&(t, s, e)| t == track && s < start + len && e > start) {
            return track;
        }
        track += 1;
    }
}

/// The audio channel and Playlist clip `addClip` inserts for a decoded sound track.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClipInsert {
    /// The new channel; `mixer_track` is -1, so the host claims a free insert.
    pub channel: ChannelDef,
    /// The new clip; `channel` is -1, so the host sets it to the pushed channel's index.
    pub clip: Clip,
    pub track: i32,
    /// The song is switched to Song mode.
    pub play_mode: PlayMode,
}

/// `addClip`: an audioClip channel for `sample_path` and its audio clip at `start..start+length`,
/// on the first Playlist track with nothing in that span (`occupied`: track, start, end).
pub fn audio_clip_insert(
    name: &str,
    sample_path: &str,
    start: i64,
    length: i64,
    occupied: &[(i32, i64, i64)],
) -> AudioClipInsert {
    let mut channel = ChannelDef::default();
    channel.name = name.to_string();
    channel.instrument = InstrumentKind::AudioClip;
    channel.sampler.declick_mode = 1; // FL's AudioTrack.fst
    channel.sample_path = sample_path.to_string();
    channel.mixer_track = -1; // the host calls Song::claim_free_insert
    let track = first_free_track(occupied, start, length);
    let clip = Clip { kind: ClipKind::Audio, track, start, length, ..Default::default() };
    AudioClipInsert { channel, clip, track, play_mode: PlayMode::Song }
}

/// The "Send audio to playlist" cache folder and status text (`sendAudioToPlaylist`).
pub const SEND_AUDIO_FOLDER: &str = "video-audio";
pub const SEND_AUDIO_STATUS: &str = "Extracting the sound...";

/// What extracting the sound track starts (`sendAudioToPlaylist`): the cached WAV's name in
/// [`SEND_AUDIO_FOLDER`] (the host creates the folder, extracts unless the WAV is already there,
/// and shows the status; the delay is captured now).
#[derive(Clone, Debug, PartialEq)]
pub struct SendAudioRequest {
    pub wav_name: String,
    pub folder: &'static str,
    pub delay_seconds: f64,
    pub status: &'static str,
}

/// The extraction gate: the resolved video must exist and have sound.
pub fn send_audio_request(
    settings: &Settings,
    info: &Info,
    exists_as_file: bool,
    resolved_path: &str,
    mtime_ms: i64,
) -> Option<SendAudioRequest> {
    if !exists_as_file || !info.has_audio {
        return None;
    }
    let name = resolved_path.rsplit(['/', '\\']).next().unwrap_or(resolved_path);
    let stem = match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => name,
    };
    let wav_name = crate::video_tracks::extract_audio_wav_name(stem, resolved_path, mtime_ms);
    Some(SendAudioRequest { wav_name, folder: SEND_AUDIO_FOLDER, delay_seconds: seconds(settings.delay), status: SEND_AUDIO_STATUS })
}

/// The decoded sound track `addClip` needs (the host loads the sample: frames / rate, the WAV's
/// name and path, and the Playlist's occupied spans).
#[derive(Clone, Debug, PartialEq)]
pub struct SendAudioSample {
    pub frames: i64,
    pub rate: f64,
    pub bpm: f64,
    pub ppq: f64,
    pub name: String,
    pub path: String,
    pub occupied: Vec<(i32, i64, i64)>,
}

/// What the extraction thread's completion does (`sendAudioToPlaylist`'s callback).
#[derive(Clone, Debug, PartialEq)]
pub enum SendAudioOutcome {
    /// The editor is gone: nothing, not even a refresh.
    Gone,
    /// Refresh the controls only (extraction failed, or the sample would not load).
    RefreshOnly,
    /// Insert the audio clip (then refresh).
    AddClip(AudioClipInsert),
}

/// The completion decision: a kept (existing or extracted) WAV whose sample loads becomes the
/// audio clip at the delay; anything else refreshes.
pub fn send_audio_finished(
    alive: bool,
    wav_exists: bool,
    extract_ok: bool,
    delay_seconds: f64,
    sample: Option<&SendAudioSample>,
) -> SendAudioOutcome {
    if !alive {
        return SendAudioOutcome::Gone;
    }
    if wav_exists || extract_ok {
        if let Some(s) = sample {
            let length = audio_clip_ticks(s.frames, s.rate, s.bpm, s.ppq);
            let start = delay_ticks(delay_seconds, s.bpm, s.ppq);
            return SendAudioOutcome::AddClip(audio_clip_insert(&s.name, &s.path, start, length, &s.occupied));
        }
    }
    SendAudioOutcome::RefreshOnly
}

/// FL's time-display menu order (72 before 60 before Auto).
pub const TIME_DISPLAY_MENU_ORDER: [i32; 15] = [
    time_display::HMS,
    time_display::SMPTE23976,
    time_display::SMPTE24,
    time_display::SMPTE25,
    time_display::SMPTE2997DROP,
    time_display::SMPTE2997,
    time_display::SMPTE30,
    time_display::SMPTE48,
    time_display::SMPTE50,
    time_display::SMPTE5994DROP,
    time_display::SMPTE5994,
    time_display::SMPTE72,
    time_display::SMPTE60,
    time_display::SMPTE120,
    time_display::SMPTEAUTO,
];

/// What an options-menu entry does (`showOptions`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OptionAction {
    /// A submenu header: shown, never runs.
    Label,
    ToggleEnableAudio,
    ToggleDock,
    ToggleKeepAspect,
    SetTimeDisplay(i32),
    SendAudioToPlaylist,
    /// Open the delay type-in (the host shows the box).
    SetDelay,
    DelayToSongPosition,
    ClearDelay,
    LocateFfmpeg,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionEntry {
    pub label: String,
    pub action: OptionAction,
    pub ticked: bool,
    pub enabled: bool,
}

/// The options menu as data. `delay_label` is the submenu header's current delay text.
pub fn options_menu(settings: &Settings, info: &Info, delay_label: &str) -> Vec<OptionEntry> {
    let mut out = vec![
        OptionEntry { label: "Enable audio".into(), action: OptionAction::ToggleEnableAudio, ticked: settings.enable_audio, enabled: true },
        OptionEntry { label: "Dock control panel".into(), action: OptionAction::ToggleDock, ticked: settings.dock, enabled: true },
        OptionEntry { label: "Keep aspect ratio".into(), action: OptionAction::ToggleKeepAspect, ticked: settings.keep_aspect, enabled: true },
    ];
    for &mode in &TIME_DISPLAY_MENU_ORDER {
        let auto = mode == time_display::SMPTEAUTO;
        let label = if mode == time_display::HMS {
            "Hours:Minutes:Seconds:Ms".to_string()
        } else if auto {
            format!("SMPTE (Auto : {:.2} fps)", info.fps)
        } else {
            crate::video_player::time_display_name(mode).to_string()
        };
        out.push(OptionEntry {
            label,
            action: OptionAction::SetTimeDisplay(mode),
            ticked: settings.time_display == mode,
            enabled: !auto || (info.fps > 0.0 && info.fps <= 120.0),
        });
    }
    out.push(OptionEntry {
        label: "Send audio to playlist".into(),
        action: OptionAction::SendAudioToPlaylist,
        ticked: false,
        enabled: info.has_audio,
    });
    out.push(OptionEntry { label: format!("Delay playback by {delay_label}"), action: OptionAction::Label, ticked: false, enabled: false });
    out.push(OptionEntry { label: "Set...".into(), action: OptionAction::SetDelay, ticked: false, enabled: true });
    out.push(OptionEntry {
        label: "Delay playback until the song position".into(),
        action: OptionAction::DelayToSongPosition,
        ticked: false,
        enabled: true,
    });
    out.push(OptionEntry {
        label: "No delay".into(),
        action: OptionAction::ClearDelay,
        ticked: false,
        enabled: settings.delay != 0,
    });
    out.push(OptionEntry { label: "Locate ffmpeg...".into(), action: OptionAction::LocateFfmpeg, ticked: false, enabled: true });
    out
}

/// Applies an options entry to the settings. False: nothing in the settings changes (the host
/// runs the action: the type-in, the extraction, the chooser).
pub fn apply_option(settings: &mut Settings, action: OptionAction, song_position_seconds: f64) -> bool {
    match action {
        OptionAction::ToggleEnableAudio => settings.enable_audio = !settings.enable_audio,
        OptionAction::ToggleDock => settings.dock = !settings.dock,
        OptionAction::ToggleKeepAspect => settings.keep_aspect = !settings.keep_aspect,
        OptionAction::SetTimeDisplay(mode) => settings.time_display = mode,
        OptionAction::DelayToSongPosition => settings.delay = units(song_position_seconds),
        OptionAction::ClearDelay => settings.delay = 0,
        OptionAction::Label | OptionAction::SendAudioToPlaylist | OptionAction::SetDelay | OptionAction::LocateFfmpeg => return false,
    }
    true
}

/// Time the decoder should show: before the video starts, hold the start frame.
pub fn decode_shown_time(now_time: f64, start_seconds: f64) -> f64 {
    if now_time < 0.0 { start_seconds.max(0.0) } else { now_time.max(0.0) }
}

/// What to ask the frame decoder for: `(shown_time, moving)`.
/// `moving` is false before the video, and false at/after the end unless looping.
pub fn decode_request(model: &EditorModel, transport_moving: bool) -> (f64, bool) {
    let shown = decode_shown_time(model.now_time, seconds(model.settings.start));
    let moving = transport_moving
        && model.now_time >= 0.0
        && (model.settings.looping || model.now_time < model.end_time() - 1e-3);
    (shown, moving)
}

/// Which time label's in-place type-in is open (`openTypeIn`: 0 start, 1 end, anything else now).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeInKind {
    Start,
    End,
    Now,
}

impl TypeInKind {
    pub fn from_which(which: i32) -> Self {
        match which {
            0 => TypeInKind::Start,
            1 => TypeInKind::End,
            _ => TypeInKind::Now,
        }
    }
}

/// The in-place type-in box over a time label (`typeTime` / `typeNow`): its caption and the label's
/// current text in the time display, which the box starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeInBox {
    pub kind: TypeInKind,
    pub caption: &'static str,
    pub initial: String,
}

/// Opens the type-in for `which` (`openTypeIn`): `None` while a box is already open (the C++
/// keeps one at a time).
pub fn open_type_in(model: &EditorModel, which: i32, already_open: bool) -> Option<TypeInBox> {
    if already_open {
        return None;
    }
    let kind = TypeInKind::from_which(which);
    let frames = model.settings.time_display != time_display::HMS;
    let caption = match (kind, frames) {
        (TypeInKind::Start, true) => "Start time (H:M:S:Frame)",
        (TypeInKind::Start, false) => "Start time (H:M:S:MS)",
        (TypeInKind::End, true) => "End time (H:M:S:Frame)",
        (TypeInKind::End, false) => "End time (H:M:S:MS)",
        (TypeInKind::Now, true) => "Current time (H:M:S:Frame)",
        (TypeInKind::Now, false) => "Current time (H:M:S:MS)",
    };
    let value = match kind {
        TypeInKind::Start => seconds(model.settings.start),
        TypeInKind::End => model.end_time(),
        TypeInKind::Now => model.now_time.max(0.0),
    };
    let initial = crate::video_player::format_time(value, model.settings.time_display, model.info.fps);
    Some(TypeInBox { kind, caption, initial })
}

/// What accepting the type-in does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TypeInEffect {
    /// Not a time: nothing changes.
    None,
    /// The start or end was set (`setRange` of the typed time, never before 0).
    Range,
    /// The current time was typed: seek there (`seekVideo`).
    Seek(SeekAction),
}

/// Accepts the typed text of a time label's type-in (`typeTime` / `typeNow`'s callbacks).
pub fn accept_type_in(
    model: &mut EditorModel,
    kind: TypeInKind,
    typed: &str,
    bpm: f64,
    ppq: f64,
    player_running: bool,
) -> TypeInEffect {
    let Some(t) = parse_time(typed, model.settings.time_display, model.info.fps) else {
        return TypeInEffect::None;
    };
    match kind {
        TypeInKind::Start => {
            model.set_range(true, t.max(0.0));
            TypeInEffect::Range
        }
        TypeInKind::End => {
            model.set_range(false, t.max(0.0));
            TypeInEffect::Range
        }
        TypeInKind::Now => {
            let t = if model.info.duration > 0.0 {
                t.clamp(0.0, model.info.duration)
            } else {
                t.max(0.0)
            };
            TypeInEffect::Seek(model.seek(t, bpm, ppq, player_running))
        }
    }
}

/// The delay box's title and text (`typeDelay`).
pub const DELAY_BOX_TITLE: &str = "Delay playback (H:M:S:MS)";
pub const DELAY_BOX_MESSAGE: &str = "The video starts when the song reaches this time.";

/// The delay box's initial text: the delay in H:M:S:MS.
pub fn delay_box_initial(settings: &Settings, info: &Info) -> String {
    crate::video_player::format_time(seconds(settings.delay), time_display::HMS, info.fps)
}

/// Accepts the delay box (`typeDelay`'s OK): the typed H:M:S:MS becomes the delay. True when the
/// delay changes (an unchanged edit does nothing, as `edit` suppresses it); false on Cancel or a
/// text that is not a time.
pub fn accept_delay(settings: &mut Settings, typed: &str, ok: bool) -> bool {
    if !ok {
        return false;
    }
    let Some(t) = parse_time(typed, time_display::HMS, 0.0) else {
        return false;
    };
    let delay = units(t);
    let changed = delay != settings.delay;
    settings.delay = delay;
    changed
}

// ---------------------------------------------------------------------------------------------------------------
// The editor's own state across its timer, reloads and the detached window (`loadedPath`,
// `lastState`, `frames`, the window, `rail.now`, `panelBack.overlay`): the decisions of
// `timerCallback`, `refreshControls`, `reload` / `changeListenerCallback` and `detach` / `attach`
// as data. The widgets, the decoder and the probes stay with the host.

/// The main surface's message while its picture is in the detached window (`timerCallback`).
pub const DETACHED_MAIN_MESSAGE: &str = "The video is in its own window";

/// What `showStill` does to the surface and the locate button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillEffect {
    pub locate_visible: bool,
    pub repaint: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerViewState {
    loaded_path: String,
    last_state: Vec<u8>,
    frames: i64,
    detached: bool,
    rail_now: f64,
    panel_overlay: bool,
    still_shown: bool,
}

impl Default for PlayerViewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerViewState {
    pub fn new() -> Self {
        Self {
            loaded_path: String::new(),
            last_state: Vec::new(),
            frames: -1,
            detached: false,
            rail_now: 0.0,
            panel_overlay: false,
            still_shown: false,
        }
    }

    pub fn loaded_path(&self) -> &str {
        &self.loaded_path
    }

    pub fn frames(&self) -> i64 {
        self.frames
    }

    pub fn is_detached(&self) -> bool {
        self.detached
    }

    pub fn rail_now(&self) -> f64 {
        self.rail_now
    }

    pub fn panel_overlay(&self) -> bool {
        self.panel_overlay
    }

    pub fn still_shown(&self) -> bool {
        self.still_shown
    }

    /// `showStill`: the host puts the still on the surface; the locate button hides (until the
    /// next `refreshControls`, whose [`surface_state`] decides again) and the surface repaints.
    pub fn show_still(&mut self) -> StillEffect {
        self.still_shown = true;
        StillEffect { locate_visible: false, repaint: true }
    }

    /// `resized`: the panel backdrop overlays the picture unless the panel is docked.
    pub fn note_resized(&mut self, dock: bool) {
        self.panel_overlay = !dock;
    }

    /// `changeListenerCallback`: the channel's plugin state changed since last time (and the
    /// caller reloads). False with no channel, or an unchanged state.
    pub fn plugin_state_changed(&mut self, present: bool, state: &[u8]) -> bool {
        if !present || state == self.last_state.as_slice() {
            return false;
        }
        self.last_state = state.to_vec();
        true
    }

    /// `reload` after the settings were re-read: `resolved_path` is the resolved settings path and
    /// `info` its probe (the host probes an empty path as no info). `None` when the path is the
    /// one already loaded; the effect tells the host the decoder's new source (`""` without
    /// video) and whether to size the decoder (only while docked), and resets `frames`.
    pub fn reload(&mut self, resolved_path: &str, info: &Info) -> Option<ReloadEffect> {
        if resolved_path == self.loaded_path {
            return None;
        }
        self.loaded_path = resolved_path.to_string();
        self.frames = -1;
        Some(ReloadEffect {
            source_path: if info.has_video { resolved_path.to_string() } else { String::new() },
            size_decoder: !self.detached,
        })
    }

    /// `detach`: front the window when it is open, nothing without a video, else open it (named
    /// for the settings path's file) and reset `frames`.
    pub fn detach(&mut self, info: &Info, settings_path: &str) -> DetachAction {
        if self.detached {
            return DetachAction::Front;
        }
        if !info.has_video {
            return DetachAction::NoVideo;
        }
        self.detached = true;
        self.frames = -1;
        let name = settings_path.rsplit(['/', '\\']).next().unwrap_or(settings_path).to_string();
        DetachAction::Open { window_name: name }
    }

    /// `attach`: the window closes (the host untoggles detach, clears the surface message, sizes
    /// the decoder and refreshes the controls) and `frames` resets.
    pub fn attach(&mut self) {
        self.detached = false;
        self.frames = -1;
    }

    /// `chooseFfmpeg`'s completion: a gone editor or a result that is no existing file changes
    /// nothing. A located ffmpeg sets the location (the host), clears the media caches, forgets
    /// the loaded path and reloads — `resolved_path` / `info` are that reload's (the host re-reads
    /// the settings, resolves and probes; `present` is whether a channel def was found, without
    /// which the reload does nothing) — then touches the song without undoing (the instrument
    /// asks for its sound track again).
    pub fn ffmpeg_chosen(
        &mut self,
        alive: bool,
        chosen: Option<&str>,
        exists_as_file: bool,
        present: bool,
        resolved_path: &str,
        info: &Info,
    ) -> FfmpegChoice {
        if !alive {
            return FfmpegChoice::Gone;
        }
        let Some(location) = chosen.filter(|_| exists_as_file) else {
            return FfmpegChoice::NotAFile;
        };
        self.loaded_path.clear();
        let reload = if present { self.reload(resolved_path, info) } else { None };
        FfmpegChoice::Located(FfmpegLocated {
            location: location.to_string(),
            clear_caches: true,
            reload,
            edit_song_noop: true,
        })
    }

    /// One `timerCallback` frame decision: publish the decoded frame to the surface it belongs to
    /// when its pixels or the decoder's frame count changed (the host copies the frame and sets
    /// that surface's keep-aspect from the settings), clear the main surface picture to
    /// [`DETACHED_MAIN_MESSAGE`] while detached, and the play icon / rail repaint / now label.
    pub fn timer_frame(
        &mut self,
        model: &EditorModel,
        moving: bool,
        image_changed: bool,
        frame_count: u64,
        main_image_valid: bool,
    ) -> TimerFrame {
        let publish = image_changed || self.frames != frame_count as i64;
        if publish {
            self.frames = frame_count as i64;
        }
        let rail_repaint = (self.rail_now - model.now_time).abs() > 1e-4;
        if rail_repaint {
            self.rail_now = model.now_time;
        }
        TimerFrame {
            target_detached: self.detached,
            publish,
            clear_main_image: self.detached && main_image_valid,
            play_pause_icon: moving,
            rail_repaint,
            now_label: crate::video_player::format_time(model.now_time, model.settings.time_display, model.info.fps),
        }
    }

    /// `refreshControls`' widget state from the settings and info.
    pub fn controls_state(&self, settings: &Settings, info: &Info) -> ControlsState {
        ControlsState {
            loop_toggled: settings.looping,
            slave_toggled: settings.slave,
            sound_icon_muted: settings.mute,
            sound_toggled: settings.mute,
            keep_aspect: settings.keep_aspect,
            controls_enabled: info.has_video,
            rail_duration: info.duration,
            rail_start: seconds(settings.start),
            rail_end: if settings.end > 0 { seconds(settings.end) } else { 0.0 },
            start_label: crate::video_player::format_time(seconds(settings.start), settings.time_display, info.fps),
            end_label: crate::video_player::format_time(
                if settings.end > 0 { seconds(settings.end) } else { info.duration },
                settings.time_display,
                info.fps,
            ),
            needs_resize: self.panel_overlay == settings.dock,
        }
    }
}

/// What `reload` changed for the decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadEffect {
    /// The decoder's new source path (empty without a video).
    pub source_path: String,
    /// Size the decoder for the docked surface (not while detached).
    pub size_decoder: bool,
}

/// What `detach` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetachAction {
    /// The window is open: bring it to front.
    Front,
    /// No video: nothing.
    NoVideo,
    /// Open the detached window, named for the video file.
    Open { window_name: String },
}

/// One timer tick's frame, icon and rail decisions (`timerCallback`).
#[derive(Clone, Debug, PartialEq)]
pub struct TimerFrame {
    /// The frame belongs on the detached surface (else the panel's surface).
    pub target_detached: bool,
    pub publish: bool,
    /// Detached with a picture still on the main surface: clear it (its message is
    /// [`DETACHED_MAIN_MESSAGE`]).
    pub clear_main_image: bool,
    /// The play button shows pause while moving, play otherwise.
    pub play_pause_icon: bool,
    pub rail_repaint: bool,
    pub now_label: String,
}

/// The panel widgets' state (`refreshControls`).
#[derive(Clone, Debug, PartialEq)]
pub struct ControlsState {
    pub loop_toggled: bool,
    pub slave_toggled: bool,
    /// The sound button's icon is mute when true, sound otherwise.
    pub sound_icon_muted: bool,
    pub sound_toggled: bool,
    pub keep_aspect: bool,
    /// The start / end / loop / play / stop controls are enabled with a video.
    pub controls_enabled: bool,
    pub rail_duration: f64,
    pub rail_start: f64,
    /// 0 when no end is set (the rail then runs to the duration).
    pub rail_end: f64,
    pub start_label: String,
    pub end_label: String,
    /// The backdrop overlay is stale against the dock setting: layout again.
    pub needs_resize: bool,
}

/// A located ffmpeg (`chooseFfmpeg`'s callback): the host sets the location, clears the media
/// caches, applies the reload effect, and touches the song without an undo entry.
#[derive(Clone, Debug, PartialEq)]
pub struct FfmpegLocated {
    pub location: String,
    pub clear_caches: bool,
    pub reload: Option<ReloadEffect>,
    pub edit_song_noop: bool,
}

/// What locating ffmpeg does.
#[derive(Clone, Debug, PartialEq)]
pub enum FfmpegChoice {
    /// The editor is gone.
    Gone,
    /// Cancelled, or the result is no existing file.
    NotAFile,
    Located(FfmpegLocated),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_box_parses_hms_and_frames() {
        // H:M:S:MS
        assert_eq!(parse_time("1:2:3:4", time_display::HMS, 0.0), Some(3723.004));
        assert_eq!(parse_time("2", time_display::HMS, 0.0), Some(2.0));
        assert_eq!(parse_time("1:30", time_display::HMS, 0.0), Some(1.03));
        assert_eq!(parse_time("-1:00", time_display::HMS, 0.0), Some(-1.0));
        // 25 fps: the last part is a frame
        assert_eq!(parse_time("0:0:1:12", time_display::SMPTE25, 0.0), Some(1.48));
        assert_eq!(parse_time("0:0:0:25", time_display::SMPTE25, 0.0), Some(0.0)); // 25 % 25
        // bad input
        assert_eq!(parse_time("", time_display::HMS, 0.0), None);
        assert_eq!(parse_time("1:x", time_display::HMS, 0.0), None);
        assert_eq!(parse_time("1:2:3:4:5", time_display::HMS, 0.0), None);
        assert_eq!(parse_time("1.5", time_display::HMS, 0.0), None);
    }

    #[test]
    fn time_box_adversarial_inputs() {
        // the frame part is rounded to whole ms, as JUCE's roundToInt
        assert_eq!(parse_time("0:0:0:1", time_display::SMPTE24, 0.0), Some(0.042)); // round (1000 / 24)
        assert_eq!(parse_time("0:0:0:1", time_display::SMPTE25, 0.0), Some(0.04));
        assert_eq!(parse_time("0:0:0:1", time_display::SMPTE30, 0.0), Some(0.033)); // round (1000 / 30)
        assert_eq!(parse_time("0:0:0:1", time_display::SMPTEAUTO, 29.97), Some(0.033));
        // the video rate rounds to 0 fps: typingFps keeps it at 1
        assert_eq!(parse_time("0:0:0:1", time_display::SMPTEAUTO, 0.4), Some(0.0));
        // a minus anywhere means negative (JUCE removes every '-')
        assert_eq!(parse_time("1-2", time_display::HMS, 0.0), Some(-12.0));
        assert_eq!(parse_time("-", time_display::HMS, 0.0), None);
        // empty tokens are dropped (StringArray::fromTokens)
        assert_eq!(parse_time("1::2", time_display::HMS, 0.0), Some(1.002));
        assert_eq!(parse_time(" 1 : 2 ", time_display::HMS, 0.0), Some(1.002));
        // huge numbers saturate instead of overflowing
        assert_eq!(parse_time("999999999999999999999999", time_display::HMS, 0.0), Some(i64::MAX as f64));
        // only ASCII digits, at most 4 parts
        assert_eq!(parse_time("1:2:3:4:5", time_display::SMPTE25, 0.0), None);
        assert_eq!(parse_time("١", time_display::HMS, 0.0), None); // an Arabic digit
        assert_eq!(parse_time("1: 2", time_display::HMS, 0.0), Some(1.002));
    }

    #[test]
    fn typing_rates() {
        assert_eq!(typing_fps(time_display::SMPTE23976, 0.0), 24);
        assert_eq!(typing_fps(time_display::SMPTE2997DROP, 0.0), 30);
        assert_eq!(typing_fps(time_display::SMPTEAUTO, 29.97), 30);
        assert_eq!(typing_fps(time_display::HMS, 50.0), 1);
        assert_eq!(typing_fps(time_display::SMPTE5994DROP, 0.0), 60);
    }

    #[test]
    fn range_edits_stay_ordered() {
        let mut m = EditorModel { info: Info { duration: 30.0, ..Default::default() }, ..Default::default() };
        m.set_range(true, 10.0);
        assert_eq!(seconds(m.settings.start), 10.0);
        m.set_range(false, 5.0);
        assert_eq!(seconds(m.settings.end), 5.0);
        assert_eq!(seconds(m.settings.start), 5.0);
        m.set_range(true, 20.0);
        m.set_range(false, 100.0); // the video has 30 s
        assert_eq!(seconds(m.settings.end), 30.0);
        m.settings.end = units(25.0);
        m.set_range(true, 40.0);
        assert_eq!(m.settings.end, m.settings.start); // start pushes the end
    }

    #[test]
    fn transport_follows_the_slave_switch() {
        let mut m = EditorModel { info: Info { duration: 10.0, has_video: true, ..Default::default() }, ..Default::default() };
        assert_eq!(m.play_pause(false, false), TransportAction::EnginePlay);
        assert_eq!(m.play_pause(true, false), TransportAction::EngineStop);
        assert_eq!(m.stop_playback(), TransportAction::EngineStop);
        m.settings.slave = false;
        assert_eq!(m.play_pause(false, false), TransportAction::OwnPlay(0.0));
        m.now_time = 9.999;
        assert_eq!(m.play_pause(false, false), TransportAction::OwnPlay(0.0)); // at the end: from the start
        assert_eq!(m.play_pause(false, true), TransportAction::OwnPause);
        assert_eq!(m.stop_playback(), TransportAction::OwnStop);
    }

    #[test]
    fn seek_is_ticks_when_slaved_and_own_play_otherwise() {
        let mut m = EditorModel { info: Info { duration: 10.0, ..Default::default() }, ..Default::default() };
        m.settings.slave = true;
        m.settings.start = units(2.0);
        m.settings.delay = units(0.5);
        assert_eq!(m.seek(3.0, 120.0, 960.0, false), SeekAction::SongTicks((1.5 * 2.0 * 960.0) as f64));
        m.settings.slave = false;
        assert_eq!(m.seek(3.0, 120.0, 960.0, true), SeekAction::OwnPlay { seconds: 3.0, then_pause: false });
        assert_eq!(m.seek(3.0, 120.0, 960.0, false), SeekAction::OwnPlay { seconds: 3.0, then_pause: true });
        assert_eq!(m.now_time, 3.0);
    }

    #[test]
    fn arrow_keys_step_one_frame() {
        // at 25 fps a step is 0.04 s; left never goes before 0, right clamps at the duration
        // through the shared seek
        let mut m = EditorModel { info: Info { duration: 10.0, fps: 25.0, ..Default::default() }, ..Default::default() };
        m.settings.slave = false;
        assert_eq!(m.frame_step(), 0.04);
        m.now_time = 1.0;
        assert_eq!(m.key_seek(ArrowKey::Right, 120.0, 960.0, true), Some(SeekAction::OwnPlay { seconds: 1.0 + 1.0 / 25.0, then_pause: false }));
        assert_eq!(m.now_time, 1.0 + 1.0 / 25.0);
        assert_eq!(m.key_seek(ArrowKey::Left, 120.0, 960.0, true), Some(SeekAction::OwnPlay { seconds: 1.0, then_pause: false }));
        m.now_time = 0.02;
        assert_eq!(m.key_seek(ArrowKey::Left, 120.0, 960.0, true), Some(SeekAction::OwnPlay { seconds: 0.0, then_pause: false }));
        m.now_time = 9.99;
        assert_eq!(m.key_seek(ArrowKey::Right, 120.0, 960.0, true), Some(SeekAction::OwnPlay { seconds: 10.0, then_pause: false }));
        assert_eq!(m.now_time, 10.0);
        // any other key is not handled and does not move the model
        assert_eq!(m.key_seek(ArrowKey::Other, 120.0, 960.0, true), None);
        assert_eq!(m.now_time, 10.0);
        // a rate of 1 fps or below (or none) steps at 30 fps, as in the C++
        for fps in [0.0, 0.5, 1.0, f64::NAN, f64::NEG_INFINITY] {
            let m = EditorModel { info: Info { fps, ..Default::default() }, ..Default::default() };
            assert_eq!(m.frame_step(), 1.0 / 30.0, "fps {fps}");
        }
        // slaved, the step goes through the song-ticks seek
        let mut m = EditorModel { info: Info { duration: 10.0, fps: 50.0, ..Default::default() }, ..Default::default() };
        m.settings.slave = true;
        m.now_time = 1.0;
        let a = m.key_seek(ArrowKey::Right, 120.0, 960.0, false);
        assert_eq!(a, Some(SeekAction::SongTicks((1.0 + 1.0 / 50.0) * 120.0 / 60.0 * 960.0)))
    }

    #[test]
    fn timer_and_request() {
        let mut m = EditorModel { info: Info { duration: 10.0, has_video: true, ..Default::default() }, ..Default::default() };
        m.settings.delay = units(1.0);
        assert!(m.tick(2.0, true, None));
        assert_eq!(m.now_time, 1.0); // the video starts at the song's 1 s
        assert!(m.tick(0.5, true, None));
        assert_eq!(m.now_time, -0.5);
        assert!(!m.should_request(true)); // before the video
        m.now_time = 1.0;
        assert!(m.should_request(true));
        assert!(!m.should_request(false));
        m.settings.slave = false;
        assert!(m.tick(9.0, true, Some((4.0, true))));
        assert_eq!(m.now_time, 4.0);
    }

    #[test]
    fn decoder_size_fits_the_surface() {
        let m = EditorModel { info: Info { has_video: true, width: 1280, height: 720, ..Default::default() }, ..Default::default() };
        assert_eq!(m.size_for(640, 640, 1.0), Some((640, 360)));
        assert_eq!(m.size_for(1920, 1080, 1.0), Some((1280, 720))); // never up
        assert_eq!(m.size_for(640, 640, 2.0), Some((1280, 720))); // DPI 2 fits again
        assert_eq!(m.size_for(320, 180, 1.0), Some((320, 180)));
        assert_eq!(m.size_for(640, 640, 0.5), Some((640, 360))); // DPI never below 1
        assert_eq!(m.size_for(0, 100, 1.0), None);
        assert_eq!(EditorModel::default().size_for(640, 640, 1.0), None); // no video
    }

    #[test]
    fn panel_layout_matches_the_cpp_rects() {
        let l = panel_layout(600, 420, true);
        assert_eq!(l.panel, Rect::new(0, 318, 600, 102));
        assert_eq!(l.surface, Rect::new(0, 0, 600, 318)); // docked: above the panel
        assert_eq!(l.load, Rect::new(10, 324, 32, 32));
        assert_eq!(l.options, Rect::new(46, 329, 18, 22)); // centred in its 18x32 slot, after the 4px gap
        assert_eq!(l.slave.x, 10 + 32 + 4 + 18 + 52);
        // transport pill is contiguous
        assert_eq!(l.loop_button.x + 32, l.play.x);
        assert_eq!(l.play.x + 32, l.stop.x);
        assert_eq!(l.detach.x + 20, 590); // detach's right edge at the panel's inner right
        assert_eq!(l.volume.x + 30, l.sound.x - 2);
        assert_eq!(l.rail.h, 24);
        assert!(l.rail.y > l.now_label.y);
        let undocked = panel_layout(600, 420, false);
        assert_eq!(undocked.surface, Rect::new(0, 0, 600, 420)); // panel over the video's bottom
        assert_eq!(undocked.load, l.load);
        // the time row: start left, end right, now in between
        assert_eq!(l.start_label.x, 10);
        assert_eq!(l.end_label.x + l.end_label.w, 590);
        assert!(l.now_label.x > l.set_start.x && l.now_label.x + l.now_label.w < l.set_end.x);
        assert_eq!(detached_size(&Info { width: 1920, height: 1080, ..Default::default() }), (960, 540));
        assert_eq!(detached_size(&Info { width: 640, height: 360, ..Default::default() }), (640, 360));
        assert_eq!(detached_size(&Info::default()), (640, 360));
    }

    #[test]
    fn rail_and_frame_seeks() {
        let mut m = EditorModel { info: Info { duration: 10.0, fps: 25.0, ..Default::default() }, ..Default::default() };
        m.settings.start = units(2.0);
        m.settings.end = units(8.0);
        m.now_time = 5.0;
        // rail of width 220: inner 10..210 maps 0..10 s; range 2..8 s -> 50..170; knob at 5 s -> 110
        assert_eq!(m.rail_geometry(220), Some((50.0, 170.0, 110.0)));
        assert_eq!(m.rail_seek_at(10, 220), Some(0.0));
        assert_eq!(m.rail_seek_at(110, 220), Some(5.0));
        assert_eq!(m.rail_seek_at(999, 220), Some(10.0));
        assert_eq!(m.rail_seek_at(-50, 220), Some(0.0));
        // frame steps at 25 fps (own transport, was running)
        m.settings.slave = false;
        assert_eq!(m.frame_seek(1, 120.0, 960.0, true), SeekAction::OwnPlay { seconds: 5.04, then_pause: false });
        assert_eq!(m.frame_seek(-1, 120.0, 960.0, true), SeekAction::OwnPlay { seconds: 5.0, then_pause: false });
        m.now_time = 0.0;
        assert_eq!(m.frame_seek(-1, 120.0, 960.0, true), SeekAction::OwnPlay { seconds: 0.0, then_pause: false });
        let empty = EditorModel::default();
        assert_eq!(empty.rail_seek_at(10, 220), None);
        assert_eq!(empty.rail_geometry(220), None);
    }

    #[test]
    fn surface_message_and_status_line() {
        let info = Info { has_video: true, has_audio: false, width: 1280, height: 720, fps: 29.97, duration: 62.5 };
        let mut settings = Settings { path: "clip.mp4".into(), ..Default::default() };
        // readable: no message, delay shown in the status line
        settings.delay = units(1.5);
        let st = surface_state(&settings, &info, "clip.mp4", true, true, true, "AVFoundation");
        assert_eq!(st.message, "");
        assert!(!st.show_locate);
        let line = status_line(&settings, &info, "AVFoundation");
        assert!(line.starts_with("1280x720, 29.97 fps, 0:01:02:500, no sound, AVFoundation"), "{line}");
        assert!(line.contains("Delay playback by 0:00:01:500"));
        // missing file
        let st = surface_state(&settings, &info, "clip.mp4", false, true, true, "");
        assert_eq!(st.message, "The video was not found:\nclip.mp4");
        // unreadable file (exists, no video): the cannot-read message; locate shows without ffmpeg
        let no_video = Info::default();
        let st = surface_state(&settings, &no_video, "clip.mp4", true, true, false, "");
        assert!(st.message.contains("install ffmpeg") && st.show_locate);
        let st = surface_state(&settings, &no_video, "clip.mp4", true, true, true, "");
        assert!(!st.show_locate);
        // no video at all / no decoder
        let mut empty = Settings::default();
        empty.path = String::new();
        assert!(surface_state(&empty, &info, "", false, true, true, "").message.starts_with("No video"));
        let st = surface_state(&settings, &info, "clip.mp4", true, false, false, "");
        assert!(st.message.contains("install ffmpeg") && st.show_locate);
        // load resets the range and takes the video's size
        let mut m = EditorModel::default();
        m.settings.start = units(3.0);
        m.settings.end = units(9.0);
        m.load_into("clip.mp4", &info);
        assert_eq!((m.settings.start, m.settings.end, m.settings.width, m.settings.height), (0, 0, 1280, 720));
    }

    #[test]
    fn options_menu_and_audio_clip_placement() {
        let info = Info { has_audio: true, fps: 29.97, ..Default::default() };
        let mut settings = Settings { enable_audio: true, ..Default::default() };
        let menu = options_menu(&settings, &info, "0:00:01:500");
        assert_eq!(menu[0].action, OptionAction::ToggleEnableAudio);
        assert!(menu[0].ticked && !menu[1].ticked);
        let auto = menu.iter().find(|e| e.action == OptionAction::SetTimeDisplay(time_display::SMPTEAUTO)).unwrap();
        assert_eq!(auto.label, "SMPTE (Auto : 29.97 fps)");
        assert!(auto.enabled);
        assert!(menu.iter().find(|e| matches!(e.action, OptionAction::SetTimeDisplay(i32::MAX))).is_none());
        // menu order: 72 before 60, Auto last of the display modes
        let modes: Vec<i32> = menu.iter().filter_map(|e| match e.action {
            OptionAction::SetTimeDisplay(m) => Some(m),
            _ => None,
        }).collect();
        assert_eq!(modes, TIME_DISPLAY_MENU_ORDER.to_vec());
        assert!(menu.iter().find(|e| e.action == OptionAction::SendAudioToPlaylist).unwrap().enabled);
        assert!(!menu.iter().find(|e| e.action == OptionAction::ClearDelay).unwrap().enabled);
        // applying toggles / sets; host actions change nothing
        assert!(apply_option(&mut settings, OptionAction::ToggleDock, 0.0) && settings.dock);
        assert!(apply_option(&mut settings, OptionAction::DelayToSongPosition, 2.5) && settings.delay == units(2.5));
        assert!(apply_option(&mut settings, OptionAction::ClearDelay, 0.0) && settings.delay == 0);
        assert!(!apply_option(&mut settings, OptionAction::SendAudioToPlaylist, 0.0));
        // audio placement: 2 s at 48 kHz, 120 bpm -> 4 beats; first free track avoids overlaps
        assert_eq!(audio_clip_ticks(96000, 48000.0, 120.0, 960.0), 4 * 960);
        assert_eq!(audio_clip_ticks(96000, 48000.0, 60.0, 960.0), 2 * 960);
        assert_eq!(audio_clip_ticks(10, 48000.0, 120.0, 960.0), 240); // the ppq/4 floor
        assert_eq!(audio_clip_ticks(0, 48000.0, 120.0, 960.0), 240);
        assert_eq!(audio_clip_ticks(96000, 48000.0, 0.0, 960.0), 240); // the tempo floor
        assert_eq!(delay_ticks(1.5, 120.0, 960.0), 3 * 960);
        assert_eq!(delay_ticks(-1.5, 120.0, 960.0), -3 * 960);
        assert_eq!(delay_ticks(1.0, 60.0, 96.0), 96);
        assert_eq!(first_free_track(&[], 0, 10), 0);
        assert_eq!(first_free_track(&[(0, 0, 100)], 100, 50), 0); // only touches: free
        assert_eq!(first_free_track(&[(0, 0, 100)], 50, 50), 1);
        assert_eq!(first_free_track(&[(0, 100, 200)], 0, 100), 0);
        assert_eq!(first_free_track(&[(0, 100, 200)], 100, 100), 1);
        assert_eq!(first_free_track(&[(0, 100, 200)], 200, 10), 0);
        assert_eq!(first_free_track(&[(0, 0, 100), (1, 0, 100)], 50, 50), 2);
        assert_eq!(first_free_track(&[(0, 0, 30), (1, 5, 40)], 20, 5), 2);
        assert!(is_video_drop("a.MP4") && is_video_drop("b.gif") && !is_video_drop("c.mp3"));

        // the audio clip's channel and clip
        let ins = audio_clip_insert("Sound", "/cache/sound.wav", 200, 100, &[(0, 0, 300)]);
        assert_eq!(ins.channel.name, "Sound");
        assert_eq!(ins.channel.instrument, InstrumentKind::AudioClip);
        assert_eq!(ins.channel.sampler.declick_mode, 1);
        assert_eq!(ins.channel.sample_path, "/cache/sound.wav");
        assert_eq!(ins.channel.mixer_track, -1); // the host claims one
        assert_eq!((ins.clip.kind, ins.clip.channel), (ClipKind::Audio, -1));
        assert_eq!((ins.clip.track, ins.clip.start, ins.clip.length), (1, 200, 100));
        assert_eq!(ins.track, 1);
        assert_eq!(ins.play_mode, PlayMode::Song);
        let ins = audio_clip_insert("S", "/x.wav", 0, 10, &[]);
        assert_eq!((ins.track, ins.clip.track, ins.clip.uid), (0, 0, 0));
        assert!(!ins.clip.muted);
        assert_eq!(audio_clip_insert("S", "/x.wav", 0, 10, &[(0, 0, 5), (1, 0, 5)]).track, 2);
    }

    #[test]
    fn decode_request_holds_start_before_video_and_stops_at_end() {
        let mut m = EditorModel {
            info: Info { duration: 10.0, has_video: true, ..Default::default() },
            settings: Settings { start: units(2.0), end: units(8.0), ..Default::default() },
            ..Default::default()
        };
        // before the delay / before the start: show the start frame, not moving
        m.now_time = -0.5;
        assert_eq!(decode_shown_time(m.now_time, seconds(m.settings.start)), 2.0);
        assert_eq!(decode_request(&m, true), (2.0, false));

        // in range and moving: show current time, moving
        m.now_time = 5.0;
        assert_eq!(decode_shown_time(m.now_time, seconds(m.settings.start)), 5.0);
        assert_eq!(decode_request(&m, true), (5.0, true));
        assert_eq!(decode_request(&m, false), (5.0, false)); // transport stopped

        // at/after end: hold frame (not moving) unless looping
        m.now_time = 8.0;
        assert_eq!(decode_request(&m, true), (8.0, false));
        m.now_time = 9.0;
        assert_eq!(decode_request(&m, true), (9.0, false));
        m.settings.looping = true;
        assert_eq!(decode_request(&m, true), (9.0, true));

        // before-video but start unset: clamp to 0
        m.settings.start = 0;
        m.now_time = -1.0;
        assert_eq!(decode_shown_time(m.now_time, seconds(m.settings.start)), 0.0);
    }

    #[test]
    fn type_in_boxes_match_the_labels() {
        let mut m = EditorModel {
            info: Info { duration: 125.0, fps: 25.0, ..Default::default() },
            settings: Settings { start: units(62.0), end: units(125.0), ..Default::default() },
            now_time: 30.25,
        };
        // H:M:S:MS captions, and the label's text as the box starts with it
        assert_eq!(
            open_type_in(&m, 0, false),
            Some(TypeInBox { kind: TypeInKind::Start, caption: "Start time (H:M:S:MS)", initial: "0:01:02:000".into() })
        );
        assert_eq!(open_type_in(&m, 1, false).unwrap().caption, "End time (H:M:S:MS)");
        assert_eq!(open_type_in(&m, 1, false).unwrap().initial, "0:02:05:000");
        assert_eq!(open_type_in(&m, 2, false).unwrap().kind, TypeInKind::Now);
        assert_eq!(open_type_in(&m, 2, false).unwrap().caption, "Current time (H:M:S:MS)");
        assert_eq!(open_type_in(&m, 2, false).unwrap().initial, "0:00:30:250");
        // anything but 0 / 1 is the current time; an open box blocks the next one
        assert_eq!(open_type_in(&m, 99, false).unwrap().kind, TypeInKind::Now);
        assert_eq!(open_type_in(&m, -1, false).unwrap().kind, TypeInKind::Now);
        assert_eq!(open_type_in(&m, 0, true), None);
        // an unset end shows the video's end; a negative now shows 0
        m.settings.end = 0;
        assert_eq!(open_type_in(&m, 1, false).unwrap().initial, "0:02:05:000");
        m.now_time = -3.0;
        assert_eq!(open_type_in(&m, 2, false).unwrap().initial, "0:00:00:000");
        // SMPTE modes take the frame captions
        m.settings.time_display = time_display::SMPTE25;
        m.settings.start = units(62.0);
        m.now_time = 30.25;
        let b = open_type_in(&m, 0, false).unwrap();
        assert_eq!(b.caption, "Start time (H:M:S:Frame)");
        assert_eq!(b.initial, "0:01:02:00");
        assert_eq!(open_type_in(&m, 1, false).unwrap().caption, "End time (H:M:S:Frame)");
        assert_eq!(open_type_in(&m, 2, false).unwrap().caption, "Current time (H:M:S:Frame)");
    }

    #[test]
    fn type_in_accept_edits_range_and_seeks() {
        let mut m = EditorModel { info: Info { duration: 30.0, ..Default::default() }, ..Default::default() };
        // the range: typed, clamped at duration, never negative
        assert_eq!(accept_type_in(&mut m, TypeInKind::Start, "0:00:10:500", 120.0, 960.0, false), TypeInEffect::Range);
        assert_eq!(seconds(m.settings.start), 10.5);
        assert_eq!(accept_type_in(&mut m, TypeInKind::End, "20", 120.0, 960.0, false), TypeInEffect::Range);
        assert_eq!(seconds(m.settings.end), 20.0);
        assert_eq!(accept_type_in(&mut m, TypeInKind::End, "100", 120.0, 960.0, false), TypeInEffect::Range);
        assert_eq!(seconds(m.settings.end), 30.0); // the video's end
        assert_eq!(accept_type_in(&mut m, TypeInKind::Start, "-5", 120.0, 960.0, false), TypeInEffect::Range);
        assert_eq!(m.settings.start, 0);
        // not a time: nothing changes, whatever the label
        for (kind, typed) in [(TypeInKind::Start, ""), (TypeInKind::End, "abc"), (TypeInKind::Now, "1:2:3:4:5"), (TypeInKind::Now, "1.5")] {
            let (settings, now) = (m.settings.clone(), m.now_time);
            assert_eq!(accept_type_in(&mut m, kind, typed, 120.0, 960.0, false), TypeInEffect::None, "{typed:?}");
            assert_eq!((m.settings.clone(), m.now_time), (settings, now), "{typed:?}");
        }
        // the current time, slaved: song ticks from start - delay, clamped to the video
        m.settings.start = 0;
        m.settings.delay = units(0.5);
        assert_eq!(
            accept_type_in(&mut m, TypeInKind::Now, "0:00:03:000", 120.0, 960.0, false),
            TypeInEffect::Seek(SeekAction::SongTicks(3.5 * 2.0 * 960.0))
        );
        assert_eq!(m.now_time, 3.0);
        assert_eq!(
            accept_type_in(&mut m, TypeInKind::Now, "100", 120.0, 960.0, false),
            TypeInEffect::Seek(SeekAction::SongTicks(30.5 * 2.0 * 960.0))
        );
        assert_eq!(accept_type_in(&mut m, TypeInKind::Now, "-10", 120.0, 960.0, false), TypeInEffect::Seek(SeekAction::SongTicks(0.5 * 2.0 * 960.0)));
        assert_eq!(m.now_time, 0.0);
        // not slaved: own play, paused after when the player was not running
        m.settings.slave = false;
        assert_eq!(
            accept_type_in(&mut m, TypeInKind::Now, "3", 120.0, 960.0, true),
            TypeInEffect::Seek(SeekAction::OwnPlay { seconds: 3.0, then_pause: false })
        );
        assert_eq!(
            accept_type_in(&mut m, TypeInKind::Now, "4", 120.0, 960.0, false),
            TypeInEffect::Seek(SeekAction::OwnPlay { seconds: 4.0, then_pause: true })
        );
        // no duration: the seek lands on 0
        let mut empty = EditorModel::default();
        assert_eq!(accept_type_in(&mut empty, TypeInKind::Now, "5", 120.0, 960.0, false), TypeInEffect::Seek(SeekAction::SongTicks(0.0)));
        assert_eq!(empty.now_time, 0.0);
    }

    #[test]
    fn type_in_accept_property_and_delay_box() {
        use crate::test_util::Rng;
        let mut rng = Rng::new(0x71e5_1a11);
        for _ in 0..300 {
            let (h, min, s, ms) = (rng.below(3), rng.below(60), rng.below(60), rng.below(1000));
            let typed = format!("{h}:{min}:{s}:{ms}");
            let t = ((h as f64 * 60.0 + min as f64) * 60.0 + s as f64) + ms as f64 / 1000.0;
            let mut m = EditorModel {
                info: Info { duration: 1.0e9, ..Default::default() },
                ..Default::default()
            };
            m.settings.slave = false;
            match [TypeInKind::Start, TypeInKind::End, TypeInKind::Now][rng.usize_below(3)] {
                TypeInKind::Start => {
                    assert_eq!(accept_type_in(&mut m, TypeInKind::Start, &typed, 120.0, 960.0, false), TypeInEffect::Range, "{typed}");
                    assert!((seconds(m.settings.start) - t).abs() < 1e-6, "{typed}");
                }
                TypeInKind::End => {
                    assert_eq!(accept_type_in(&mut m, TypeInKind::End, &typed, 120.0, 960.0, false), TypeInEffect::Range, "{typed}");
                    assert!((seconds(m.settings.end) - t).abs() < 1e-6, "{typed}");
                }
                TypeInKind::Now => {
                    assert_eq!(
                        accept_type_in(&mut m, TypeInKind::Now, &typed, 120.0, 960.0, false),
                        TypeInEffect::Seek(SeekAction::OwnPlay { seconds: t, then_pause: true }),
                        "{typed}"
                    );
                    assert_eq!(m.now_time, t, "{typed}");
                }
            }
        }
        // random text: the model changes exactly when the text parses as a time in the model's display
        for _ in 0..300 {
            let mut m = EditorModel { info: Info { duration: 30.0, fps: 25.0, ..Default::default() }, ..Default::default() };
            m.settings.time_display = time_display::SMPTE25;
            let (settings, now) = (m.settings.clone(), m.now_time);
            let typed = rng.string(8);
            let effect = accept_type_in(&mut m, TypeInKind::Now, &typed, 120.0, 960.0, false);
            assert_eq!(effect == TypeInEffect::None, parse_time(&typed, time_display::SMPTE25, 25.0).is_none(), "{typed:?}");
            if effect == TypeInEffect::None {
                assert_eq!((m.settings, m.now_time), (settings, now), "{typed:?}");
            }
        }
        // the delay box: H:M:S:MS in and out, Cancel and garbage change nothing, an unchanged
        // value is no edit
        assert_eq!(DELAY_BOX_TITLE, "Delay playback (H:M:S:MS)");
        assert_eq!(DELAY_BOX_MESSAGE, "The video starts when the song reaches this time.");
        let mut settings = Settings { delay: units(2.5), ..Default::default() };
        let info = Info { fps: 25.0, ..Default::default() };
        assert_eq!(delay_box_initial(&settings, &info), "0:00:02:500");
        assert!(!accept_delay(&mut settings, "3", false));
        assert_eq!(settings.delay, units(2.5));
        assert!(!accept_delay(&mut settings, "garbage", true));
        assert_eq!(settings.delay, units(2.5));
        assert!(accept_delay(&mut settings, "0:00:03:250", true));
        assert_eq!(settings.delay, units(3.25));
        assert!(!accept_delay(&mut settings, "0:00:03:250", true));
        assert!(accept_delay(&mut settings, "-5", true));
        assert_eq!(settings.delay, 0);
    }

    #[test]
    fn controls_state_matches_refresh_controls() {
        let mut state = PlayerViewState::new();
        let info = Info { duration: 30.0, fps: 25.0, has_video: true, ..Default::default() };
        let settings = Settings {
            looping: true,
            slave: false,
            mute: true,
            keep_aspect: false,
            dock: true,
            start: units(2.0),
            end: units(8.0),
            ..Default::default()
        };
        let c = state.controls_state(&settings, &info);
        assert_eq!((c.loop_toggled, c.slave_toggled, c.sound_icon_muted, c.sound_toggled), (true, false, true, true));
        assert!(!c.keep_aspect && c.controls_enabled);
        assert_eq!((c.rail_duration, c.rail_start, c.rail_end), (30.0, 2.0, 8.0));
        assert_eq!((c.start_label.as_str(), c.end_label.as_str()), ("0:00:02:000", "0:00:08:000"));
        // the backdrop overlay starts false; docked needs a relayout until resized sets it
        assert!(c.needs_resize == (state.panel_overlay() == settings.dock));
        state.note_resized(true);
        assert!(!state.panel_overlay());
        assert!(!state.controls_state(&settings, &info).needs_resize);
        // an unset end: rail end 0, label at the video's end; no video disables the controls
        let settings = Settings { end: 0, dock: false, ..Default::default() };
        let c = state.controls_state(&settings, &info);
        assert_eq!(c.rail_end, 0.0);
        assert_eq!(c.end_label, "0:00:30:000");
        assert!(!state.controls_state(&settings, &Info::default()).controls_enabled);
    }

    #[test]
    fn timer_frame_publishes_on_change_and_repaints_the_rail_past_the_epsilon() {
        let mut state = PlayerViewState::new();
        assert_eq!(state.frames(), -1);
        let mut m = EditorModel { info: Info { duration: 30.0, ..Default::default() }, ..Default::default() };
        m.now_time = 5.0;
        // frame count -1 -> 0 publishes even with unchanged pixels; then steady state does not
        let f = state.timer_frame(&m, true, false, 0, true);
        assert!(f.publish && !f.target_detached && !f.clear_main_image && f.play_pause_icon);
        assert_eq!(f.now_label, "0:00:05:000");
        assert_eq!(state.frames(), 0);
        assert!(f.rail_repaint && state.rail_now() == 5.0);
        assert!(!state.timer_frame(&m, true, false, 0, true).publish);
        // changed pixels publish at the same count, and advance the count when it moves
        assert!(state.timer_frame(&m, true, true, 0, true).publish);
        assert!(state.timer_frame(&m, false, false, 7, true).publish);
        assert_eq!(state.frames(), 7);
        let f = state.timer_frame(&m, false, false, 7, false);
        assert!(!f.publish && !f.play_pause_icon);
        // the rail repaints only past 1e-4, and only then moves
        m.now_time = 5.00005;
        assert!(!state.timer_frame(&m, false, false, 7, false).rail_repaint);
        assert_eq!(state.rail_now(), 5.0);
        m.now_time = 5.0002;
        assert!(state.timer_frame(&m, false, false, 7, false).rail_repaint);
        assert_eq!(state.rail_now(), 5.0002);
        // a negative now labels with its sign
        m.now_time = -0.5;
        assert_eq!(state.timer_frame(&m, false, false, 7, false).now_label, "-0:00:00:500");
        // detached: frames go to the detached surface and a stale main picture is cleared
        let info = Info { has_video: true, ..Default::default() };
        assert_eq!(state.detach(&info, "/v/a.mp4"), DetachAction::Open { window_name: "a.mp4".into() });
        let f = state.timer_frame(&m, true, true, 8, true);
        assert!(f.target_detached && f.publish && f.clear_main_image);
        assert_eq!(DETACHED_MAIN_MESSAGE, "The video is in its own window");
        assert!(!state.timer_frame(&m, true, false, 8, false).clear_main_image);
    }

    #[test]
    fn reload_detach_attach_and_plugin_state_decisions() {
        use crate::test_util::Rng;
        let mut state = PlayerViewState::new();
        // the plugin state: absent channel or unchanged state is no reload
        assert!(!state.plugin_state_changed(false, &[1]));
        assert!(state.plugin_state_changed(true, &[1]));
        assert!(!state.plugin_state_changed(true, &[1]));
        assert!(state.plugin_state_changed(true, &[2, 0]));
        assert!(!state.plugin_state_changed(false, &[3]));
        // reload: a new path probes and sources the decoder, the same path does nothing
        let video = Info { has_video: true, ..Default::default() };
        assert_eq!(
            state.reload("/v/a.mp4", &video),
            Some(ReloadEffect { source_path: "/v/a.mp4".into(), size_decoder: true })
        );
        assert_eq!(state.loaded_path(), "/v/a.mp4");
        assert_eq!(state.frames(), -1);
        assert_eq!(state.reload("/v/a.mp4", &video), None);
        // no video in the new file: the decoder source empties
        assert_eq!(
            state.reload("/v/b.mp4", &Info::default()),
            Some(ReloadEffect { source_path: String::new(), size_decoder: true })
        );
        // detach needs a video; while detached, reload does not size the docked decoder
        assert_eq!(state.detach(&Info::default(), "/v/b.mp4"), DetachAction::NoVideo);
        assert!(!state.is_detached());
        assert_eq!(state.detach(&video, "/v/b.mp4"), DetachAction::Open { window_name: "b.mp4".into() });
        assert_eq!(state.detach(&Info::default(), "/v/b.mp4"), DetachAction::Front);
        assert_eq!(
            state.reload("/v/c.mp4", &video),
            Some(ReloadEffect { source_path: "/v/c.mp4".into(), size_decoder: false })
        );
        // give frames a value, then attach resets them and docks again
        let m = EditorModel::default();
        state.timer_frame(&m, false, true, 9, false);
        assert_eq!(state.frames(), 9);
        state.attach();
        assert!(!state.is_detached() && state.frames() == -1);
        assert_eq!(
            state.reload("", &Info::default()),
            Some(ReloadEffect { source_path: String::new(), size_decoder: true })
        );
        // property: reload is idempotent per path, needs_resize tracks overlay == dock,
        // and the rail following is a strict 1e-4 threshold walk
        let mut rng = Rng::new(0x5eed_1905);
        let mut state = PlayerViewState::new();
        for _ in 0..300 {
            let path = format!("/v/{}.mp4", rng.below(4));
            let was = state.loaded_path().to_string();
            let changed = state.reload(&path, &video).is_some();
            assert_eq!(changed, was != path);
            assert_eq!(state.reload(&path, &video), None);
            let dock = rng.below(2) == 0;
            state.note_resized(dock);
            let settings = Settings { dock, ..Default::default() };
            assert_eq!(state.controls_state(&settings, &info()).needs_resize, state.panel_overlay() == dock);
            let mut m = EditorModel::default();
            m.now_time = state.rail_now() + rng.f64_in(0.0, 3e-4);
            let before = state.rail_now();
            let f = state.timer_frame(&m, false, false, 0, false);
            assert_eq!(f.rail_repaint, (m.now_time - before).abs() > 1e-4);
            assert_eq!(state.rail_now(), if f.rail_repaint { m.now_time } else { before });
        }
        fn info() -> Info {
            Info::default()
        }
    }

    #[test]
    fn still_and_file_choice_gates() {
        let mut state = PlayerViewState::new();
        assert!(!state.still_shown());
        assert_eq!(state.show_still(), StillEffect { locate_visible: false, repaint: true });
        assert!(state.still_shown());

        // the chooser starts in the settings video's folder with the video filter
        let req = choose_file_request("/media/My Movies/clip.mp4");
        assert_eq!(req.title, "Load video file...");
        assert_eq!(req.directory, "/media/My Movies");
        assert_eq!(req.filter, "*.mp4;*.m4v;*.mov;*.avi;*.mkv;*.webm;*.wmv;*.flv;*.mpg;*.mpeg;*.ts;*.gif;*.ogv;*.3gp");
        assert_eq!(choose_file_request("clip.mp4").directory, "");
        assert_eq!(choose_file_request("/clip.mp4").directory, "/");
        assert_eq!(choose_file_request("C:\\v\\a.mkv").directory, "C:\\v");
        // only an existing chosen file loads
        assert_eq!(chosen_file(None, true), None);
        assert_eq!(chosen_file(Some("/v/a.mp4"), false), None);
        assert_eq!(chosen_file(Some("/v/a.mp4"), true), Some("/v/a.mp4".into()));
        // a drop loads exactly one video file
        assert_eq!(video_drop_target(&[]), None);
        assert_eq!(video_drop_target(&["/v/a.mp4"]), Some("/v/a.mp4"));
        assert_eq!(video_drop_target(&["/v/A.MP4"]), Some("/v/A.MP4"));
        assert_eq!(video_drop_target(&["/v/a.mp4", "/v/b.mp4"]), None);
        assert_eq!(video_drop_target(&["/v/a.mp3"]), None);
    }

    #[test]
    fn send_audio_gates_and_completion() {
        use crate::test_util::Rng;
        let settings = Settings { delay: units(1.5), ..Default::default() };
        let silent = Info { has_video: true, ..Default::default() };
        let sounding = Info { has_audio: true, ..Default::default() };
        // the gate: the file must exist and have sound
        assert_eq!(send_audio_request(&settings, &sounding, false, "/v/hero take.mp4", 1000), None);
        assert_eq!(send_audio_request(&settings, &silent, true, "/v/hero take.mp4", 1000), None);
        let req = send_audio_request(&settings, &sounding, true, "/v/hero take.mp4", 1000).expect("extracts");
        assert_eq!(req.wav_name, crate::video_tracks::extract_audio_wav_name("hero take", "/v/hero take.mp4", 1000));
        assert!(req.wav_name.starts_with("hero take (audio) ") && req.wav_name.ends_with(".wav"));
        assert_eq!((req.folder, req.status), (SEND_AUDIO_FOLDER, SEND_AUDIO_STATUS));
        assert_eq!((req.folder, req.status), ("video-audio", "Extracting the sound..."));
        assert_eq!(req.delay_seconds, 1.5);

        let sample = SendAudioSample {
            frames: 96000,
            rate: 48000.0,
            bpm: 120.0,
            ppq: 960.0,
            name: "hero take (audio) abc".into(),
            path: "video-audio/hero take (audio) abc.wav".into(),
            occupied: vec![],
        };
        // the editor is gone: nothing happens, however the extraction went
        assert_eq!(send_audio_finished(false, true, true, 1.5, Some(&sample)), SendAudioOutcome::Gone);
        // a failed extraction refreshes only; so does a kept WAV whose sample will not load
        assert_eq!(send_audio_finished(true, false, false, 1.5, Some(&sample)), SendAudioOutcome::RefreshOnly);
        assert_eq!(send_audio_finished(true, true, false, 1.5, None), SendAudioOutcome::RefreshOnly);
        // kept or extracted with a loaded sample: the clip lands at the delay
        for (exists, ok) in [(true, false), (false, true), (true, true)] {
            match send_audio_finished(true, exists, ok, 1.5, Some(&sample)) {
                SendAudioOutcome::AddClip(ins) => {
                    assert_eq!((ins.clip.start, ins.clip.length, ins.track), (2880, 3840, 0));
                    assert_eq!(ins.channel.name, "hero take (audio) abc");
                    assert_eq!(ins.channel.sample_path, "video-audio/hero take (audio) abc.wav");
                    assert_eq!(ins.play_mode, PlayMode::Song);
                }
                other => panic!("expected AddClip, got {other:?}"),
            }
        }
        // an occupied span at the delay pushes the clip to the next free track
        let busy = SendAudioSample { occupied: vec![(0, 0, 3000)], ..sample.clone() };
        match send_audio_finished(true, true, false, 1.5, Some(&busy)) {
            SendAudioOutcome::AddClip(ins) => assert_eq!(ins.track, 1),
            other => panic!("expected AddClip, got {other:?}"),
        }
        // property: the outcome is the C++ rule written out over random flags
        let mut rng = Rng::new(0x5aa0_1905);
        for _ in 0..300 {
            let (alive, exists, ok, loaded) = (rng.below(2) == 0, rng.below(2) == 0, rng.below(2) == 0, rng.below(3) != 0);
            let delay = rng.f64_in(0.0, 10.0);
            let got = send_audio_finished(alive, exists, ok, delay, if loaded { Some(&sample) } else { None });
            let want_clip = alive && (exists || ok) && loaded;
            match got {
                SendAudioOutcome::Gone => assert!(!alive && !want_clip),
                SendAudioOutcome::RefreshOnly => assert!(alive && !want_clip),
                SendAudioOutcome::AddClip(ins) => {
                    assert!(want_clip);
                    assert_eq!(ins.clip.start, delay_ticks(delay, 120.0, 960.0));
                    assert_eq!(ins.clip.length, audio_clip_ticks(96000, 48000.0, 120.0, 960.0));
                }
            }
        }
    }

    #[test]
    fn locate_ffmpeg_request_and_completion() {
        use crate::test_util::Rng;
        let req = locate_ffmpeg_request();
        assert_eq!((req.title, req.directory), ("Locate ffmpeg", ""));
        #[cfg(target_os = "windows")]
        assert_eq!(req.filter, "ffmpeg.exe");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(req.filter, "*");

        let video = Info { has_video: true, has_audio: true, ..Default::default() };
        let mut state = PlayerViewState::new();
        state.reload("/v/a.mp4", &video);
        // gone editor, cancelled and non-file results change nothing
        assert_eq!(state.ffmpeg_chosen(false, Some("/opt/ffmpeg"), true, true, "/v/a.mp4", &video), FfmpegChoice::Gone);
        assert_eq!(state.ffmpeg_chosen(true, None, true, true, "/v/a.mp4", &video), FfmpegChoice::NotAFile);
        assert_eq!(state.ffmpeg_chosen(true, Some("/opt/ffmpeg"), false, true, "/v/a.mp4", &video), FfmpegChoice::NotAFile);
        assert_eq!(state.loaded_path(), "/v/a.mp4");
        // located: caches cleared, the loaded path forgotten and reloaded (frames reset by reload)
        let m = EditorModel::default();
        state.timer_frame(&m, false, true, 7, false);
        assert_eq!(state.frames(), 7);
        assert_eq!(
            state.ffmpeg_chosen(true, Some("/opt/ffmpeg"), true, true, "/v/a.mp4", &video),
            FfmpegChoice::Located(FfmpegLocated {
                location: "/opt/ffmpeg".into(),
                clear_caches: true,
                reload: Some(ReloadEffect { source_path: "/v/a.mp4".into(), size_decoder: true }),
                edit_song_noop: true,
            })
        );
        assert_eq!((state.loaded_path(), state.frames()), ("/v/a.mp4", -1));
        // no channel def: the location still lands and the loaded path still clears, no reload
        assert_eq!(
            state.ffmpeg_chosen(true, Some("/opt/ff2"), true, false, "/v/b.mp4", &video),
            FfmpegChoice::Located(FfmpegLocated { location: "/opt/ff2".into(), clear_caches: true, reload: None, edit_song_noop: true })
        );
        assert_eq!(state.loaded_path(), "");
        // an empty resolved path reloads to nothing (cleared == resolved); detached does not size
        assert_eq!(
            state.ffmpeg_chosen(true, Some("/opt/ff3"), true, true, "", &Info::default()),
            FfmpegChoice::Located(FfmpegLocated { location: "/opt/ff3".into(), clear_caches: true, reload: None, edit_song_noop: true })
        );
        state.detach(&video, "/v/a.mp4");
        match state.ffmpeg_chosen(true, Some("/opt/ff4"), true, true, "/v/a.mp4", &video) {
            FfmpegChoice::Located(l) => {
                assert_eq!(l.reload, Some(ReloadEffect { source_path: "/v/a.mp4".into(), size_decoder: false }));
            }
            other => panic!("expected Located, got {other:?}"),
        }
        // property: the C++ rule over random flags and paths
        let mut rng = Rng::new(0xff19_1905);
        let mut state = PlayerViewState::new();
        for _ in 0..300 {
            let (alive, exists, present) = (rng.below(2) == 0, rng.below(2) == 0, rng.below(2) == 0);
            let chosen = ["", "/opt/ffmpeg", "/v/a.mp4"][rng.usize_below(3)];
            let chosen = if rng.below(3) == 0 { None } else { Some(chosen) };
            let resolved = ["", "/v/a.mp4", "/v/b.mp4"][rng.usize_below(3)];
            let was_loaded = state.loaded_path().to_string();
            let got = state.ffmpeg_chosen(alive, chosen, exists, present, resolved, &video);
            let located = alive && chosen.is_some() && exists;
            match got {
                FfmpegChoice::Gone => {
                    assert!(!alive);
                    assert_eq!(state.loaded_path(), was_loaded);
                }
                FfmpegChoice::NotAFile => {
                    assert!(alive && !located);
                    assert_eq!(state.loaded_path(), was_loaded);
                }
                FfmpegChoice::Located(l) => {
                    assert!(located);
                    assert_eq!(l.location, chosen.unwrap());
                    assert!(l.clear_caches && l.edit_song_noop);
                    let want_reload = present && !resolved.is_empty();
                    assert_eq!(l.reload.is_some(), want_reload);
                    assert_eq!(state.loaded_path(), if present { resolved } else { "" });
                }
            }
        }
    }
}

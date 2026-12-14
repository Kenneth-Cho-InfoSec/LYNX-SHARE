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
}

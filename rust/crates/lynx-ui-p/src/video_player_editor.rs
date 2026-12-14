//! The Video Player editor's non-drawing decisions. Port of the logic inside `VideoPlayerEditor`
//! in `src/ui/VideoPlayerView.cpp`: the decoder's size, the frame step of the arrow keys, seeking,
//! Play / Pause and Stop, the status line, the locate button and adding the sound track as a
//! playlist clip. The widgets and windows stay in the host.

use lynx_core::song::channel::{ChannelDef, InstrumentKind, AUDIO_CLIP_DECLICK_MODE};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::PPQ;
use lynx_core::song::project::PlayMode;
use lynx_core::song::Song;
use lynx_core_j::video_player::{format_time, time_display::HMS, Info, Settings};

use crate::video_media_state::ffmpeg_install_help;
use crate::video_player_view::seconds;

// One video frame at `fps` (30 when the video's rate is unknown).
pub fn frame_step(fps: f64) -> f64 {
    1.0 / if fps > 1.0 { fps } else { 30.0 }
}

// The left / right arrow keys: one frame back (not before 0) or forward.
pub fn key_seek(now: f64, left: bool, fps: f64) -> f64 {
    let frame = frame_step(fps);
    if left {
        (now - frame).max(0.0)
    } else {
        now + frame
    }
}

// The decoder's picture size for an area: the video fitted in it, never larger than the source,
// with the display's scale. None when there is no video or the area is empty.
pub fn size_decoder(area: (i32, i32), info: (i32, i32), has_video: bool, dpi: f32) -> Option<(i32, i32)> {
    if !has_video || area.0 <= 0 || area.1 <= 0 || info.0 <= 0 || info.1 <= 0 {
        return None;
    }
    let scale = 1.0_f64.min((area.0 as f64 / info.0 as f64).min(area.1 as f64 / info.1 as f64));
    let dpi = (dpi as f64).max(1.0);
    let s = 1.0_f64.min(scale * dpi);
    Some(((info.0 as f64 * s).round() as i32, (info.1 as f64 * s).round() as i32))
}

// The locate button shows when nothing can decode video, or when the file cannot be read and
// there is no ffmpeg to try.
pub fn locate_visible(no_decoder: bool, unreadable: bool, ffmpeg_exists: bool) -> bool {
    no_decoder || (unreadable && !ffmpeg_exists)
}

// What seeking does: seek the song (slaved) or play the video from `time`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeekAction {
    EngineTicks(f64),
    Player { time: f64, pause_after: bool },
}

// The rail / label seek: `t` is a video time, clamped to the duration. Slaved, it becomes the
// song position (the video's start and delay taken off); otherwise the player plays from it,
// pausing again when it was not running.
pub fn seek_action(t: f64, duration: f64, s: &Settings, slave: bool, bpm: f64, ppq: f64, was_running: bool) -> SeekAction {
    let t = t.clamp(0.0, duration.max(0.0));
    if slave {
        let song = t - seconds(s.start) + seconds(s.delay);
        SeekAction::EngineTicks(song.max(0.0) * bpm.max(1.0) / 60.0 * ppq)
    } else {
        SeekAction::Player { time: t, pause_after: !was_running }
    }
}

// What Play / Pause does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayAction {
    EnginePlay,
    EngineStop,
    PlayerPause,
    PlayerPlay(f64),
}

// Slaved: the song's transport. Otherwise the player's own: pause when running, else play from
// the start when the end is reached, or from where it is.
pub fn play_pause_action(slave: bool, engine_playing: bool, player_running: bool, now: f64, end: f64, start: f64) -> PlayAction {
    if slave {
        return if engine_playing { PlayAction::EngineStop } else { PlayAction::EnginePlay };
    }
    if player_running {
        PlayAction::PlayerPause
    } else {
        PlayAction::PlayerPlay(if now >= end - 1e-3 { start } else { start.max(now) })
    }
}

// What Stop does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StopAction {
    EngineStop,
    PlayerStop,
}

pub fn stop_action(slave: bool) -> StopAction {
    if slave { StopAction::EngineStop } else { StopAction::PlayerStop }
}

// juce::String (v, 3) trimmed of its trailing zeros and dot.
fn fps_text(fps: f64) -> String {
    let s = format!("{fps:.3}");
    let s = s.trim_end_matches('0');
    s.trim_end_matches('.').to_string()
}

// The panel's status line: the video's details and the delay, when one is set.
pub fn status_line(info: &Info, s: &Settings, backend: &str) -> String {
    let mut out = String::new();
    if info.has_video {
        out.push_str(&format!(
            "{}x{}, {} fps, {}",
            info.width,
            info.height,
            fps_text(info.fps),
            format_time(info.duration, HMS, info.fps)
        ));
        if !info.has_audio {
            out.push_str(", no sound");
        }
        out.push_str(", ");
        out.push_str(backend);
    }
    if s.delay > 0 {
        out.push_str("  |  Delay playback by ");
        out.push_str(&format_time(seconds(s.delay), s.time_display, info.fps));
    }
    out
}

// The video a load chose: its path, and the range reset to the whole file. A readable video
// also supplies the window size kept in the settings.
pub fn apply_loaded(s: &mut Settings, path: &str, info: Option<&Info>) {
    s.path = path.to_string();
    s.start = 0;
    s.end = 0;
    if let Some(i) = info {
        if i.has_video {
            s.width = i.width;
            s.height = i.height;
        }
    }
}

// The message the video surface shows when there is no frame.
pub fn surface_message(no_decoder: bool, path: &str, exists: bool, has_video: bool, cannot_read: &str) -> String {
    if no_decoder {
        ffmpeg_install_help(false)
    } else if path.is_empty() {
        "No video\nLoad a video file (or drop one here)".to_string()
    } else if !exists {
        format!("The video was not found:\n{path}")
    } else if !has_video {
        cannot_read.to_string()
    } else {
        String::new()
    }
}

// The detached window's size: the video's, fitted in 960 x 540, or 640 x 360 when unknown.
pub fn detached_size(info: &Info) -> (i32, i32) {
    let w = if info.width > 0 { info.width } else { 640 };
    let h = if info.height > 0 { info.height } else { 360 };
    let scale = 1.0_f64.min(960.0 / w as f64).min(540.0 / h as f64);
    ((w as f64 * scale).round() as i32, (h as f64 * scale).round() as i32)
}

// A channel and playlist clip added for an audio file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AddedAudioClip {
    pub channel: i32,
    pub clip: usize,
    pub track: i32,
}

// The first playlist track with room for [start, start + length).
fn free_track(song: &Song, start: i64, length: i64) -> i32 {
    let mut track = 0;
    loop {
        let taken = song
            .playlist
            .iter()
            .any(|c| c.track == track && c.start < start + length && c.end() > start);
        if !taken {
            return track;
        }
        track += 1;
    }
}

// "Send audio to playlist" / a video's sound: the WAV as an audio clip channel on the first free
// track, starting at `delay_seconds`. `frames` / `sample_rate` are the loaded sample's.
pub fn add_audio_clip(
    song: &mut Song,
    wav_path: &str,
    name: &str,
    frames: usize,
    sample_rate: f64,
    delay_seconds: f64,
) -> Option<AddedAudioClip> {
    if wav_path.is_empty() || sample_rate <= 0.0 {
        return None;
    }
    let bpm = song.bpm.max(1.0);
    let length = ((frames as f64 / sample_rate * bpm / 60.0 * PPQ as f64) as i64).max(PPQ / 4);
    let start = (delay_seconds * bpm / 60.0 * PPQ as f64).round() as i64;
    let track = free_track(song, start, length);

    let mut c = ChannelDef::default();
    c.name = name.to_string();
    c.instrument = InstrumentKind::AudioClip;
    c.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE;
    c.sample_path = wav_path.to_string();
    c.mixer_track = song.claim_free_insert();
    song.channels.push(c);
    let channel = song.channels.size() as i32 - 1;

    let mut clip = Clip::default();
    clip.kind = ClipKind::Audio;
    clip.channel = channel;
    clip.track = track;
    clip.start = start;
    clip.length = length;
    song.playlist.push(clip);
    let index = song.playlist.size() - 1;
    song.mode = PlayMode::Song;
    Some(AddedAudioClip { channel, clip: index, track })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::video::VideoClip;
    use lynx_core_j::video_player;

    use crate::video_player_view::end_time;

    fn video_info() -> Info {
        Info { duration: 62.5, fps: 29.97, width: 1280, height: 720, has_video: true, has_audio: true }
    }

    #[test]
    fn frame_steps_and_key_seeks() {
        assert!((frame_step(0.0) - 1.0 / 30.0).abs() < 1e-12);
        assert!((frame_step(1.0) - 1.0 / 30.0).abs() < 1e-12);
        assert!((frame_step(25.0) - 0.04).abs() < 1e-12);
        assert!((key_seek(0.01, true, 25.0) - 0.0).abs() < 1e-12);
        assert!((key_seek(1.0, true, 25.0) - 0.96).abs() < 1e-12);
        assert!((key_seek(1.0, false, 25.0) - 1.04).abs() < 1e-12);
        assert!((key_seek(-1.0, false, 25.0) - (-0.96)).abs() < 1e-12);
    }

    #[test]
    fn the_decoder_size_fits_the_area() {
        assert_eq!(size_decoder((600, 400), (1920, 1080), true, 1.0), Some((600, 338)));
        assert_eq!(size_decoder((600, 400), (320, 240), true, 1.0), Some((320, 240)));
        // the display's scale enlarges the fitted picture, up to the source's size
        assert_eq!(size_decoder((600, 400), (1920, 1080), true, 2.0), Some((1200, 675)));
        assert_eq!(size_decoder((600, 400), (1920, 1080), true, 8.0), Some((1920, 1080)));
        assert_eq!(size_decoder((600, 400), (1920, 1080), false, 1.0), None);
        assert_eq!(size_decoder((0, 400), (1920, 1080), true, 1.0), None);
        assert_eq!(size_decoder((600, 400), (0, 1080), true, 1.0), None);
    }

    #[test]
    fn the_locate_button() {
        assert!(locate_visible(true, false, true));
        assert!(locate_visible(false, true, false));
        assert!(!locate_visible(false, true, true));
        assert!(!locate_visible(false, false, false));
    }

    #[test]
    fn seeking_in_song_time_or_the_player() {
        let mut s = Settings::default();
        s.start = 2 * video_player::UNITS_PER_SECOND;
        s.delay = video_player::UNITS_PER_SECOND;
        // 3 s of video → 2 s of song, at 120 bpm and 960 ppq
        assert_eq!(seek_action(3.0, 10.0, &s, true, 120.0, 960.0, true), SeekAction::EngineTicks(3840.0));
        // before the video's start: the song stays at 0
        assert_eq!(seek_action(-5.0, 10.0, &s, true, 120.0, 960.0, true), SeekAction::EngineTicks(0.0));
        // clamped to the duration
        assert_eq!(seek_action(99.0, 10.0, &s, true, 120.0, 960.0, true), SeekAction::EngineTicks(9.0 * 2.0 * 960.0));
        assert_eq!(seek_action(3.0, 10.0, &s, false, 120.0, 960.0, false), SeekAction::Player { time: 3.0, pause_after: true });
        assert_eq!(seek_action(3.0, 10.0, &s, false, 120.0, 960.0, true), SeekAction::Player { time: 3.0, pause_after: false });
    }

    #[test]
    fn play_pause_and_stop() {
        assert_eq!(play_pause_action(true, true, false, 1.0, 5.0, 2.0), PlayAction::EngineStop);
        assert_eq!(play_pause_action(true, false, true, 1.0, 5.0, 2.0), PlayAction::EnginePlay);
        assert_eq!(play_pause_action(false, false, true, 1.0, 5.0, 2.0), PlayAction::PlayerPause);
        assert_eq!(play_pause_action(false, false, false, 1.0, 5.0, 2.0), PlayAction::PlayerPlay(2.0));
        // at the end it starts again from the range's start
        assert_eq!(play_pause_action(false, false, false, 5.0, 5.0, 2.0), PlayAction::PlayerPlay(2.0));
        assert_eq!(stop_action(true), StopAction::EngineStop);
        assert_eq!(stop_action(false), StopAction::PlayerStop);
    }

    #[test]
    fn the_status_line() {
        let mut s = Settings::default();
        let info = video_info();
        assert_eq!(status_line(&info, &s, "ffmpeg"), "1280x720, 29.97 fps, 0:01:02:500, ffmpeg");
        let mut no_sound = info;
        no_sound.has_audio = false;
        assert_eq!(status_line(&no_sound, &s, "Fake"), "1280x720, 29.97 fps, 0:01:02:500, no sound, Fake");
        let no_video = Info::default();
        assert_eq!(status_line(&no_video, &s, ""), "");
        s.delay = 3 * video_player::UNITS_PER_SECOND;
        assert_eq!(status_line(&no_video, &s, ""), "  |  Delay playback by 0:00:03:000");
        s.time_display = lynx_core_j::video_player::time_display::SMPTE25;
        assert_eq!(status_line(&info, &s, "ffmpeg"), "1280x720, 29.97 fps, 0:01:02:500, ffmpeg  |  Delay playback by 0:00:03:00");
        // whole rates have no decimals
        let mut whole = info;
        whole.fps = 25.0;
        s.delay = 0;
        assert_eq!(status_line(&whole, &s, "ffmpeg"), "1280x720, 25 fps, 0:01:02:500, ffmpeg");
    }

    #[test]
    fn loading_resets_the_range_and_keeps_the_size() {
        let mut s = Settings::default();
        s.start = 5;
        s.end = 9;
        let info = video_info();
        apply_loaded(&mut s, "/v/a.mp4", Some(&info));
        assert_eq!((s.path.as_str(), s.start, s.end, s.width, s.height), ("/v/a.mp4", 0, 0, 1280, 720));
        // a file with no video keeps the old size
        let mut s = Settings::default();
        s.width = 100;
        s.height = 50;
        apply_loaded(&mut s, "/a.wav", Some(&Info::default()));
        assert_eq!((s.width, s.height), (100, 50));
        apply_loaded(&mut s, "/a.wav", None);
        assert_eq!(s.path, "/a.wav");
    }

    #[test]
    fn the_surface_message() {
        assert!(surface_message(true, "", false, false, "x").starts_with("To read this video"));
        assert_eq!(surface_message(false, "", false, false, "x"), "No video\nLoad a video file (or drop one here)");
        assert_eq!(surface_message(false, "/v/a.mp4", false, false, "x"), "The video was not found:\n/v/a.mp4");
        assert_eq!(surface_message(false, "/v/a.mp4", true, false, "cannot read it"), "cannot read it");
        assert_eq!(surface_message(false, "/v/a.mp4", true, true, "x"), "");
    }

    #[test]
    fn the_detached_window_size() {
        assert_eq!(detached_size(&video_info()), (960, 540));
        assert_eq!(detached_size(&Info::default()), (640, 360));
        assert_eq!(detached_size(&Info { width: 320, height: 240, ..Info::default() }), (320, 240));
        assert_eq!(detached_size(&Info { width: 1920, height: 1080, ..Info::default() }), (960, 540));
    }

    #[test]
    fn the_sound_track_becomes_a_clip() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        // 1 s at 48 kHz → 1920 ticks; 1 s of delay → start 1920
        let a = add_audio_clip(&mut song, "/cache/sound.wav", "sound", 48000, 48000.0, 1.0).unwrap();
        assert_eq!(a.track, 0);
        assert_eq!(song.mode, PlayMode::Song);
        let ch = &song.channels[a.channel as usize];
        assert_eq!(ch.name, "sound");
        assert_eq!(ch.instrument, InstrumentKind::AudioClip);
        assert_eq!(ch.sampler.declick_mode, AUDIO_CLIP_DECLICK_MODE);
        assert_eq!(ch.sample_path, "/cache/sound.wav");
        let c = &song.playlist[a.clip];
        assert_eq!((c.kind, c.channel, c.track, c.start, c.length), (ClipKind::Audio, a.channel, 0, 1920, 1920));
        // another on the same span goes to the next track
        let b = add_audio_clip(&mut song, "/cache/other.wav", "other", 48000, 48000.0, 1.0).unwrap();
        assert_eq!(b.track, 1);
        // a short sample is at least a quarter note
        let mut song = Song::make_default();
        song.bpm = 120.0;
        let c = add_audio_clip(&mut song, "/cache/tiny.wav", "tiny", 1, 48000.0, 0.0).unwrap();
        assert_eq!(song.playlist[c.clip].length, PPQ / 4);
        // nothing without a path or a rate
        assert_eq!(add_audio_clip(&mut song, "", "x", 10, 48000.0, 0.0), None);
        assert_eq!(add_audio_clip(&mut song, "/x.wav", "x", 10, 0.0, 0.0), None);
    }

    #[test]
    fn end_time_is_the_set_end_or_the_video() {
        let mut s = Settings::default();
        assert_eq!(end_time(&s, 10.0), 10.0);
        s.end = 5 * video_player::UNITS_PER_SECOND;
        assert_eq!(end_time(&s, 10.0), 5.0);
    }

    // the video clip fields the C++ reads in addClip's neighbours
    #[test]
    fn a_video_clip_is_a_plain_value() {
        let c = VideoClip { path: "a.mp4".into(), start: 1.0, offset: 2.0, length: 3.0, duration: 4.0, uid: 7 };
        assert_eq!(c.end(), 4.0);
    }
}

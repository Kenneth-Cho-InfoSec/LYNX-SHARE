//! The video lanes' layout and hit testing as data. Port of the non-drawing logic of
//! `src/ui/VideoTracks.{h,cpp}` (the section between the ruler and the clip tracks).
//!
//! The JUCE view, the thumbnails, the windows and the ffmpeg mux stay with the host; this module has
//! the lane geometry, the hit parts, the track names / colours and the export-file choice.

use crate::tempo_map::TempoMap;
use crate::video_player_view::first_free_track;
use std::collections::{BTreeMap, HashSet};
use lynx_core::song::video::{videotrack, VideoClip, VideoSettings, VideoTrack};
use lynx_core::song::Song;
use lynx_core::videotime::{nearest_rate, Rate};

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

// ---------------------------------------------------------------------------------------------------------------
// Filmstrip thumbnails (`makeThumbs` / `thumbAt`): at most ~300 small frames per file. The decoding stays with the
// host; the plan, the frame times and the nearest decoded thumbnail are data.

pub const THUMB_HEIGHT: i32 = 54;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbPlan {
    pub width: i32,
    pub height: i32,
    pub interval: f64,
    pub count: usize,
    pub duration: f64,
}

/// The thumbnail strip's size, spacing and count; `None` when nothing can be drawn (no video, no
/// duration or no size: the C++ sets the strip done).
pub fn thumb_plan(has_video: bool, duration: f64, width: i32, height: i32) -> Option<ThumbPlan> {
    if !has_video || !duration.is_finite() || duration <= 0.0 || width <= 0 || height <= 0 {
        return None;
    }
    let h = THUMB_HEIGHT;
    let w = ((h as f64 * width as f64 / height as f64).round() as i32).clamp(24, 128) & !1;
    let interval = (duration / 300.0).max(0.5);
    let count = (duration / interval).ceil() as usize;
    Some(ThumbPlan { width: w, height: h, interval, count, duration })
}

/// The thumbnail passes, coarse to fine: every 8th frame, then 4th, 2nd, all.
pub const THUMB_STRIDES: [i32; 4] = [8, 4, 2, 1];

/// The file time thumbnail `index` is taken at: the middle of its interval, kept a frame short of
/// the end. `frameDur` is one frame at the video's rate (30 when it has none).
pub fn thumb_frame_time(plan: &ThumbPlan, index: usize, fps: f64) -> f64 {
    let frame_dur = 1.0 / if fps > 1.0 { fps } else { 30.0 };
    (plan.duration - frame_dur).min(index as f64 * plan.interval + plan.interval * 0.5)
}

/// The thumbnail shown at a file time: the nearest decoded one, earlier first. `valid[i]` says
/// whether image `i` is decoded yet.
pub fn thumb_at(interval: f64, valid: &[bool], file_seconds: f64) -> Option<usize> {
    let n = valid.len();
    if n == 0 || !(interval > 0.0) || !interval.is_finite() {
        return None;
    }
    let i = ((file_seconds / interval).floor() as i64).clamp(0, n as i64 - 1) as usize;
    for d in 0..n {
        if d <= i && valid[i - d] {
            return Some(i - d);
        }
        if i + d < n && valid[i + d] {
            return Some(i + d);
        }
    }
    None
}

/// One file's thumbnail strip state (`ThumbStrip` in the C++): the decoded frames
/// themselves stay with the host (they are JUCE images there), so this keeps only
/// the strip's bookkeeping — the interval and size `makeThumbs` fills in, how many
/// frames are ready, and whether the background pass has finished.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbStrip {
    /// Seconds between thumbnails (1.0 until the probe has set the real spacing).
    pub interval: f64,
    pub width: i32,
    pub height: i32,
    pub ready: i32,
    pub done: bool,
}

impl Default for ThumbStrip {
    fn default() -> Self {
        ThumbStrip { interval: 1.0, width: 0, height: 0, ready: 0, done: false }
    }
}

/// The strips, cached per path (`strips` under `stripLock` in the C++: an ordered map,
/// so paths always iterate in sorted order). The host owns the single background
/// thumbnail thread; the cache only says whether a path is new.
#[derive(Default)]
pub struct ThumbStripCache {
    strips: BTreeMap<String, ThumbStrip>,
}

impl ThumbStripCache {
    /// `thumbsFor`: the path's strip, created on first use. The returned flag is that
    /// creation — exactly when the C++ adds the `makeThumbs` job to the thread pool;
    /// a cached strip is returned as-is and schedules nothing. The map's lock is the
    /// caller's to hold across this call, as in the C++.
    pub fn strip_for(&mut self, path: &str) -> (&ThumbStrip, bool) {
        let created = !self.strips.contains_key(path);
        let s = self.strips.entry(path.to_string()).or_default();
        (s, created)
    }

    /// The cached strip for `path`, without creating one (`strips[path]` may be null
    /// in the C++: a path never asked for has no strip).
    pub fn get(&self, path: &str) -> Option<&ThumbStrip> {
        self.strips.get(path)
    }

    /// The strip being filled in for a path the cache already holds (the `makeThumbs`
    /// job's handle); `None` for a path that was never requested.
    pub fn get_mut(&mut self, path: &str) -> Option<&mut ThumbStrip> {
        self.strips.get_mut(path)
    }

    pub fn len(&self) -> usize {
        self.strips.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strips.is_empty()
    }

    /// The cached paths, in the C++ `std::map`'s sorted order.
    pub fn paths(&self) -> Vec<&str> {
        self.strips.keys().map(String::as_str).collect()
    }
}

/// The ffmpeg arguments that decode the whole strip as raw BGRA frames.
pub fn thumb_ffmpeg_args(ffmpeg: &str, path: &str, plan: &ThumbPlan) -> Vec<String> {
    vec![
        ffmpeg.to_string(),
        "-nostdin".into(),
        "-v".into(),
        "quiet".into(),
        "-i".into(),
        path.to_string(),
        "-an".into(),
        "-sn".into(),
        "-vf".into(),
        format!("fps=1/{:.6},scale={}:{}", plan.interval, plan.width, plan.height),
        "-pix_fmt".into(),
        "bgra".into(),
        "-f".into(),
        "rawvideo".into(),
        "-".into(),
    ]
}

// ---------------------------------------------------------------------------------------------------------------
// The decoded-WAV cache names (`cachedWav`, `extractAudio`).

/// A stable 64-bit string hash for cache file names. The C++ uses JUCE's `String::hashCode64`;
/// the hash is only ever part of a cache file name, so any stable 64-bit hash behaves the same.
/// This one is FNV-1a.
pub fn hash64(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hex64(v: u64) -> String {
    format!("{v:x}")
}

/// The cached WAV and its `.check` sidecar for a decoded source (`cachedWav`): the key is the
/// source's full path, modification time and size, so a changed file makes a new name.
pub fn cached_wav_names(stem: &str, suffix: &str, full_path: &str, mtime_ms: i64, size: i64) -> (String, String) {
    let key = format!("{}-{}-{}", hex64(hash64(full_path)), hex64(mtime_ms as u64), hex64(size as u64));
    let wav = format!("{stem}{suffix}{}.wav", hex64(hash64(&key)));
    let check = format!("{wav}.check");
    (wav, check)
}

/// The WAV name `extractAudio` gives an extracted sound track: the source's stem, " (audio) " and
/// the first 8 characters of the path / modification-time key.
pub fn extract_audio_wav_name(stem: &str, full_path: &str, mtime_ms: i64) -> String {
    let key = format!("{}-{}", hex64(hash64(full_path)), hex64(mtime_ms as u64));
    format!("{stem} (audio) {}.wav", key.chars().take(8).collect::<String>())
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => name,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The checked decoded-WAV cache (`cachedWav`, `soundTrackWav`, `soundFileWav`, `soundFileProblem`):
// a WAV that fails its sidecar check (or one from before the check, without the file) is deleted,
// made again and logged once. The filesystem, the XXH3 sidecar (`core/CacheCheck.h`, ported in
// lynx-engine-e / lynx-formats-d) and the decoders stay with the host, behind `WavCacheHost`.

/// Why a cached file failed its check (the log line's words, `cachecheck::Verdict`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheVerdict {
    Ok,
    OldFormat,
    Truncated,
    Mismatch,
    Unreadable,
}

impl CacheVerdict {
    pub fn describe(self) -> &'static str {
        match self {
            CacheVerdict::Ok => "ok",
            CacheVerdict::OldFormat => "an older format without a check",
            CacheVerdict::Truncated => "its size does not match: cut short",
            CacheVerdict::Mismatch => "its content hash does not match: a changed byte",
            CacheVerdict::Unreadable => "not a cache file",
        }
    }
}

/// The host side of `cachedWav`: the cache folder, the sidecar check and the decoders.
pub trait WavCacheHost {
    fn create_directory(&mut self, folder: &str);
    /// The source's (`last modification` in ms, size in bytes) for the cache key.
    fn source_mtime_ms_and_size(&self, path: &str) -> (i64, i64);
    fn exists_as_file(&self, path: &str) -> bool;
    fn file_size(&self, path: &str) -> i64;
    fn load_file_as_data(&self, path: &str) -> Option<Vec<u8>>;
    fn load_file_as_string(&self, path: &str) -> String;
    fn delete_file(&mut self, path: &str);
    fn replace_with_data(&mut self, path: &str, data: &[u8]) -> bool;
    fn move_file_to(&mut self, from: &str, to: &str) -> bool;
    /// `core/CacheCheck.h`'s `sidecarMatches` / `sidecarText` (XXH3-64).
    fn sidecar_matches(&self, sidecar: &str, data: &[u8]) -> CacheVerdict;
    fn sidecar_text(&self, data: &[u8]) -> String;
    /// `cachecheck::reportRebuilt`: one log line per rebuilt file.
    fn report_rebuilt(&mut self, file: &str, why: CacheVerdict);
    /// `media::extractAudioToWav` / `media::extractSoundFileToWav` (the latter also reports
    /// whether there is no decoder at all, as its `noDecoder` out-parameter does).
    fn extract_audio_to_wav(&mut self, video: &str, wav: &str) -> bool;
    fn extract_sound_file_to_wav(&mut self, file: &str, wav: &str) -> (bool, bool);
}

fn join_path(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else if folder.ends_with(['/', '\\']) {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    }
}

/// The notice `soundFileProblem` shows, as data (the host shows it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundFileProblem {
    pub id: String,
    pub text: String,
    pub detail: String,
    pub action_text: String,
    /// The install help the action shows (`soundFileMessage(file, true)`); empty without an action.
    pub action_message: String,
}

/// `cachedWav`'s session state: the WAVs already checked this session and the sound files already
/// told about (the C++'s two static sets). One cache is used from one thread at a time, as the
/// C++ holds its lock for a whole `cachedWav`.
#[derive(Clone, Debug, Default)]
pub struct WavCache {
    checked: HashSet<String>,
    told: HashSet<String>,
}

impl WavCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// `cachedWav`: the decoded copy of `source` as a checked WAV in `folder` (made by `extract`
    /// the first time; `None` when it could not be made).
    pub fn cached_wav(
        &mut self,
        host: &mut dyn WavCacheHost,
        source: &str,
        folder: &str,
        suffix: &str,
        extract: &mut dyn FnMut(&mut dyn WavCacheHost, &str, &str) -> bool,
    ) -> Option<String> {
        host.create_directory(folder);
        let (mtime_ms, size) = host.source_mtime_ms_and_size(source);
        let (wav_name, _) = cached_wav_names(file_stem(source), suffix, source, mtime_ms, size);
        let wav = join_path(folder, &wav_name);
        let check = format!("{wav}.check");
        if host.exists_as_file(&wav) && host.file_size(&wav) > 44 {
            if self.checked.contains(&wav) {
                return Some(wav);
            }
            let verdict = match host.load_file_as_data(&wav) {
                Some(data) => {
                    let sidecar = host.load_file_as_string(&check);
                    host.sidecar_matches(&sidecar, &data)
                }
                None => CacheVerdict::Unreadable,
            };
            if verdict == CacheVerdict::Ok {
                self.checked.insert(wav.clone());
                return Some(wav);
            }
            host.delete_file(&wav);
            host.delete_file(&check);
            host.report_rebuilt(&wav, verdict);
        }
        let stem = wav_name.strip_suffix(".wav").unwrap_or(&wav_name);
        let temp = join_path(folder, &format!("{stem}.part.wav"));
        let made = extract(host, source, &temp) && host.load_file_as_data(&temp).map_or(false, |data| {
            let side = host.sidecar_text(&data);
            host.replace_with_data(&check, side.as_bytes()) && host.move_file_to(&temp, &wav)
        });
        if made {
            self.checked.insert(wav.clone());
            return Some(wav);
        }
        host.delete_file(&temp);
        host.delete_file(&check);
        None
    }

    /// `soundTrackWav`: a video's sound track as a WAV in the "video-audio" cache folder.
    pub fn sound_track_wav(&mut self, host: &mut dyn WavCacheHost, video: &str) -> Option<String> {
        self.cached_wav(host, video, "video-audio", " (sound) ", &mut |h, s, t| h.extract_audio_to_wav(s, t))
    }

    /// `soundFileWav`: an unloaded audio file's sound as a WAV in the "decoded-audio" folder;
    /// when it cannot be made the user is told once (`soundFileProblem`).
    pub fn sound_file_wav(&mut self, host: &mut dyn WavCacheHost, file: &str) -> Option<String> {
        if !host.exists_as_file(file) {
            return None;
        }
        let mut no_decoder = false;
        let wav = self
            .cached_wav(host, file, "decoded-audio", " ", &mut |h, s, t| {
                let (ok, nd) = h.extract_sound_file_to_wav(s, t);
                no_decoder = nd;
                ok
            });
        let exists = wav.as_deref().map_or(false, |w| host.exists_as_file(w));
        if !exists {
            let _ = self.sound_file_problem(file, no_decoder);
        }
        wav
    }

    /// `soundFileProblem`: the once-per-file-and-reason notice; `None` when it was already shown.
    pub fn sound_file_problem(&mut self, full_path: &str, no_decoder: bool) -> Option<SoundFileProblem> {
        if !self.told.insert(format!("{full_path}|{}", if no_decoder { "n" } else { "r" })) {
            return None;
        }
        let file_name = full_path.rsplit(['/', '\\']).next().unwrap_or(full_path);
        let mut p = SoundFileProblem {
            id: format!("sample.decoder.{full_path}"),
            text: String::new(),
            detail: String::new(),
            action_text: String::new(),
            action_message: String::new(),
        };
        if no_decoder {
            p.text = format!("{file_name} needs ffmpeg to play here");
            p.detail = "Install ffmpeg (free), then load the file again.".to_string();
            p.action_text = "How to install".to_string();
            p.action_message = crate::video_media::sound_file_message(file_name, true);
        } else {
            p.text = crate::video_media::sound_file_message(file_name, false);
        }
        Some(p)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Importing a video (`importVideo`) and extracting its sound (`extractAudio`): the model edits.

#[derive(Clone, Debug, PartialEq)]
pub struct ImportPlan {
    /// The track the clip goes on (an existing index, or the new track's index when `add_track`).
    pub track: i32,
    pub add_track: bool,
    /// The frame rate taken from the video (the first video decides), when it had none set.
    pub rate: Option<Rate>,
    /// The clip's start, snapped to the frame grid.
    pub start: f64,
    /// The clip's length (the video's duration, or 10 s when it has none).
    pub duration: f64,
}

/// Where a video import puts the clip: the given track when it is valid, else the first track
/// with nothing in the clip's span, else a new track. A first video also sets the frame rate.
pub fn import_video_plan(
    tracks: &[VideoTrack],
    settings: &VideoSettings,
    fps: f64,
    song_seconds: f64,
    duration: f64,
    track: i32,
) -> ImportPlan {
    let duration = if duration > 0.0 { duration } else { 10.0 };
    let at = song_seconds.max(0.0);
    let mut add_track = false;
    let mut t = track;
    if t < 0 || t as usize >= tracks.len() {
        // the first track with nothing in the clip's span, else a new one
        t = -1;
        for (i, tr) in tracks.iter().enumerate() {
            if tr.clips.iter().all(|c| !(c.start < at + duration && c.end() > at)) {
                t = i as i32;
                break;
            }
        }
        if t < 0 {
            add_track = true;
            t = tracks.len() as i32;
        }
    }
    let rate = if settings.rate_from_video { nearest_rate(fps) } else { None };
    let mut effective = settings.clone();
    if let Some(r) = rate {
        effective.rate = r;
    }
    let start = videotrack::snap_to_frame(&effective, at);
    ImportPlan { track: t, add_track, rate, start, duration }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractAudioPlan {
    /// The audio clip's file name (and its channel name without ".wav").
    pub wav_name: String,
    pub channel_name: String,
    /// The Playlist track with no clip in the span.
    pub track: i32,
    pub start: i64,
    pub length: i64,
    pub offset: i64,
}

/// The audio clip `extractAudio` makes from a video clip: its WAV name, its song-tick span and
/// offset, and the first free Playlist track (`occupied`: track, start, end).
pub fn extract_audio_plan(
    clip: &VideoClip,
    map: &TempoMap,
    bpm: f64,
    ppq: f64,
    occupied: &[(i32, i64, i64)],
    mtime_ms: i64,
) -> ExtractAudioPlan {
    let start = map.ticks(clip.start).round() as i64;
    let end = map.ticks(clip.end()).round() as i64;
    let offset = (clip.offset * bpm.max(1.0) / 60.0 * ppq).round() as i64;
    let wav_name = extract_audio_wav_name(file_stem(&clip.path), &clip.path, mtime_ms);
    let channel_name = wav_name.strip_suffix(".wav").unwrap_or(&wav_name).to_string();
    ExtractAudioPlan {
        wav_name,
        channel_name,
        track: first_free_track(occupied, start, end - start),
        start,
        length: (end - start).max(1),
        offset,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Exporting with the video (`muxWithVideo`): the picture is placed at the clip's start and read from its offset,
// black until then, as long as the audio. `runFfmpeg` stays with the host.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MuxError {
    NoClip,
    UnreadableAudio,
    UnreadableVideo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MuxAttempt {
    /// The picture as it is (no re-encode, no quality loss).
    Copy,
    /// Re-encoded with this video codec, the audio's length kept.
    Reencode(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MuxPlan {
    /// The attempts in order; the first that succeeds wins.
    pub attempts: Vec<MuxAttempt>,
    /// The black lead-in before the clip's picture.
    pub delay: f64,
    /// From where in the video file the picture is read.
    pub from: f64,
    /// The picture's length.
    pub end: f64,
    pub audio_length: f64,
    /// One frame at the project's rate.
    pub frame: f64,
}

/// The export plan: the clip's picture placed at its start, the audio's length the limit. `video_exists`
/// is the file check; `origin` is the export's start in song time.
pub fn mux_plan(
    clip: Option<&VideoClip>,
    video_exists: bool,
    origin: f64,
    audio_length: f64,
    rate: &Rate,
) -> Result<MuxPlan, MuxError> {
    let clip = clip.ok_or(MuxError::NoClip)?;
    if audio_length <= 0.0 {
        return Err(MuxError::UnreadableAudio);
    }
    if !video_exists {
        return Err(MuxError::UnreadableVideo);
    }
    let frame = 1.0 / rate.fps().max(1.0);
    let mut delay = clip.start - origin;
    let mut from = clip.offset;
    if delay < 0.0 {
        from -= delay;
        delay = 0.0;
    }
    let end = clip.length.min(audio_length - delay);
    let mut attempts = Vec::new();
    if delay < frame * 0.5 && from < frame * 0.5 {
        attempts.push(MuxAttempt::Copy);
    }
    attempts.push(MuxAttempt::Reencode("libx264"));
    attempts.push(MuxAttempt::Reencode("mpeg4"));
    Ok(MuxPlan { attempts, delay, from, end, audio_length, frame })
}

fn seconds(v: f64) -> String {
    format!("{v:.6}")
}

fn mux_base(ffmpeg: &str) -> Vec<String> {
    vec![ffmpeg.into(), "-hide_banner".into(), "-nostdin".into(), "-y".into()]
}

/// The arguments of a [`MuxAttempt::Copy`].
pub fn mux_copy_args(ffmpeg: &str, video: &str, audio: &str, out: &str, audio_length: f64) -> Vec<String> {
    let mut a = mux_base(ffmpeg);
    a.extend([
        "-i".into(), video.into(), "-i".into(), audio.into(), "-map".into(), "0:v:0".into(), "-map".into(), "1:a:0".into(),
        "-c:v".into(), "copy".into(), "-c:a".into(), "aac".into(), "-b:a".into(), "320k".into(), "-t".into(),
        seconds(audio_length), out.into(),
    ]);
    a
}

/// The arguments of a [`MuxAttempt::Reencode`]: black until the clip starts, the clip from `from`, as long
/// as the audio.
pub fn mux_reencode_args(
    ffmpeg: &str,
    video: &str,
    audio: &str,
    out: &str,
    codec: &str,
    plan: &MuxPlan,
    rate: &Rate,
) -> Vec<String> {
    let filter = format!(
        "[0:v:0]tpad=start_duration={}:start_mode=add:color=black:stop_mode=add:stop_duration={},fps={}/{},format=yuv420p[v]",
        seconds(plan.delay),
        seconds((plan.audio_length - plan.delay - plan.end).max(0.0)),
        rate.num,
        rate.den
    );
    let mut a = mux_base(ffmpeg);
    a.extend([
        "-ss".into(), seconds(plan.from), "-t".into(), seconds(plan.frame.max(plan.end)), "-i".into(), video.into(),
        "-i".into(), audio.into(), "-filter_complex".into(), filter, "-map".into(), "[v]".into(), "-map".into(),
        "1:a:0".into(), "-c:v".into(), codec.into(),
    ]);
    if codec == "libx264" {
        a.extend(["-crf".into(), "16".into(), "-preset".into(), "medium".into()]);
    } else {
        a.extend(["-q:v".into(), "2".into()]);
    }
    a.extend([
        "-c:a".into(), "aac".into(), "-b:a".into(), "320k".into(), "-t".into(), seconds(plan.audio_length), out.into(),
    ]);
    a
}

/// What running the mux attempts came to (`muxWithVideo`'s tail).
#[derive(Clone, Debug, PartialEq)]
pub enum MuxOutcome {
    /// An attempt exited 0 and left the output file: the export is done (no error text).
    Written,
    /// Every attempt failed: the message for the user, the last attempt's trimmed log tail.
    Failed(String),
}

/// The last 600 characters of ffmpeg's log, trimmed (`log.trim().getLastCharacters (600)`).
pub fn mux_log_tail(log: &str) -> String {
    let t = log.trim();
    let chars: Vec<char> = t.chars().collect();
    let from = chars.len().saturating_sub(600);
    chars[from..].iter().collect()
}

/// Runs the mux attempts in order: the first that exits 0 and leaves the output file wins;
/// otherwise the failure message carries the last attempt's log tail. The runner returns
/// (exit code, output exists, log) per attempt; deleting the output before the attempts and
/// after a failure stays with the host, as in the C++.
pub fn run_mux_attempts(plan: &MuxPlan, mut run: impl FnMut(&MuxAttempt) -> (i32, bool, String)) -> MuxOutcome {
    let mut log = String::new();
    for attempt in &plan.attempts {
        let (code, out_exists, l) = run(attempt);
        log = l;
        if code == 0 && out_exists {
            return MuxOutcome::Written;
        }
    }
    MuxOutcome::Failed(format!("FFmpeg could not write the video:\n{}", mux_log_tail(&log)))
}

// ---------------------------------------------------------------------------------------------------------------
// The video window (`VideoWindow` in VideoTracks.cpp): the decoder fit, the burn-in box, the picture area,
// the title and messages, and the size menu. The window itself stays with the host.

/// The decoder's size for a surface: the video fitted inside (up or down), then at the display's DPI.
pub fn decoder_fit_size(surface_w: i32, surface_h: i32, info_w: i32, info_h: i32, dpi: f64) -> (i32, i32) {
    let (mut w, mut h) = (surface_w, surface_h);
    if info_w > 0 && info_h > 0 {
        let fit = (w as f64 / info_w as f64).min(h as f64 / info_h as f64);
        w = (info_w as f64 * fit).round() as i32;
        h = (info_h as f64 * fit).round() as i32;
    }
    let scale = dpi.max(1.0);
    ((w as f64 * scale).round() as i32, (h as f64 * scale).round() as i32)
}

/// Where the picture is drawn in the window: the whole window when not keeping the aspect (or with no
/// image), else the image fitted and centred.
pub fn picture_area(width: i32, height: i32, image_w: i32, image_h: i32, keep_aspect: bool) -> crate::video_player_view::Rect {
    use crate::video_player_view::Rect;
    if !keep_aspect || image_w <= 0 || image_h <= 0 {
        return Rect::new(0, 0, width, height);
    }
    let scale = (width as f64 / image_w as f64).min(height as f64 / image_h as f64);
    let w = (image_w as f64 * scale).round() as i32;
    let h = (image_h as f64 * scale).round() as i32;
    Rect::new((width - w) / 2, (height - h) / 2, w, h)
}

/// The burn-in timecode's box (white on black, bottom centre): the font is 6% of the height,
/// clamped 14..48 px; `text_width` is the measured width before the 16 px padding.
pub fn burn_in_box(width: i32, height: i32, text_width: f32) -> crate::video_player_view::Rect {
    use crate::video_player_view::Rect;
    let fh = (height as f32 * 0.06).clamp(14.0, 48.0);
    let w = text_width.ceil() as i32 + 16;
    Rect::new((width - w) / 2, height - (fh * 1.9) as i32, w, (fh * 1.4) as i32)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The window's title: the track's name, then the clip's file name while a clip shows.
pub fn window_title(track_name: &str, showing_path: Option<&str>) -> String {
    match showing_path {
        Some(path) => format!("{track_name} - {}", file_name(path)),
        None => track_name.to_string(),
    }
}

/// What the window says when it has no picture: the mute / no-video state, a missing file, or the
/// decoder's message for an unreadable one (`cannot_read`).
pub fn window_message(show: bool, muted: bool, path_exists: bool, path: &str, cannot_read: &str) -> String {
    if !show {
        if muted {
            "This video track is muted".to_string()
        } else {
            "No video at this position".to_string()
        }
    } else if !path_exists {
        format!("The video was not found:\n{path}")
    } else {
        cannot_read.to_string()
    }
}

/// The content size of the "Video size N%" menu entries (the window's border and title bar are the
/// host's).
pub fn window_size_menu(info_w: i32, info_h: i32, dpi: f64, pct: i32) -> (i32, i32) {
    let scale = dpi.max(1.0);
    (
        (info_w as f64 * pct as f64 / 100.0 / scale).round() as i32,
        (info_h as f64 * pct as f64 / 100.0 / scale).round() as i32,
    )
}

/// One `VideoWindow::timerCallback` tick's inputs. The host resolves clip paths, probes files
/// (`info_has_video` is the probe of the showing clip's path, ignored while the path is empty or
/// unchanged), and reads the decoder.
#[derive(Clone)]
pub struct WindowTickInput<'a> {
    /// The window's track, if it still exists.
    pub track: Option<&'a VideoTrack>,
    /// The playhead in song seconds (`playheadSeconds`).
    pub seconds: f64,
    /// A cue overlay is installed (`overlay()`).
    pub overlay: bool,
    pub track_title: &'a str,
    /// `platform::localFile(path).getFullPathName()` for a clip path.
    pub resolve_path: &'a dyn Fn(&str) -> String,
    pub info_has_video: bool,
    pub path_exists: bool,
    pub cannot_read: &'a str,
    /// The window's current name.
    pub current_title: &'a str,
    pub playing: bool,
    /// The decoded frame's pixels differ from the surface image's.
    pub image_changed: bool,
    pub frame_count: u64,
    pub burn_in: bool,
    /// `videotrack::timecodeOf(video, seconds)`.
    pub burn_in_seconds: f64,
    pub rate: &'a Rate,
}

/// One tick's decisions (`VideoWindow::timerCallback`).
#[derive(Clone, Debug, PartialEq)]
pub enum WindowTick {
    /// The track is gone: close the window and stop the timer; no state changed.
    Close,
    Tick(WindowTickEffects),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowTickEffects {
    /// An overlay is installed and the playhead moved past 1e-6 s since the last tick.
    pub overlay_repaint: bool,
    pub source_changed: bool,
    /// The decoder's new source when it changed (empty without a video).
    pub source_path: String,
    /// Size the decoder (on a source change).
    pub size_decoder: bool,
    /// Ask the decoder for this file time, with the transport playing state (a showing video).
    pub request: Option<(f64, bool)>,
    /// Copy the decoded frame to the surface (its pixels or the frame count changed).
    pub publish: bool,
    /// No picture: the surface image was valid or the message changed — the image is cleared
    /// and `message` set.
    pub clear_image: bool,
    /// The surface message after the tick (empty with a picture).
    pub message: String,
    pub title: String,
    pub rename: bool,
    pub burn_in: String,
    pub burn_in_repaint: bool,
}

/// `VideoWindow`'s timer state (`surface.seconds`, `shownPath`, `frames`, the surface image /
/// message / burn-in text): one tick's decisions as data. The window, decoder and probe stay
/// with the host.
#[derive(Clone, Debug)]
pub struct VideoWindowTimer {
    seconds: f64,
    shown_path: String,
    info_has_video: bool,
    frames: i64,
    image_valid: bool,
    message: String,
    timecode: String,
}

impl Default for VideoWindowTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoWindowTimer {
    pub fn new() -> Self {
        Self {
            seconds: 0.0,
            shown_path: String::new(),
            info_has_video: false,
            frames: -1,
            image_valid: false,
            message: String::new(),
            timecode: String::new(),
        }
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn shown_path(&self) -> &str {
        &self.shown_path
    }

    pub fn info_has_video(&self) -> bool {
        self.info_has_video
    }

    pub fn frames(&self) -> i64 {
        self.frames
    }

    pub fn image_valid(&self) -> bool {
        self.image_valid
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn tick(&mut self, input: &WindowTickInput<'_>) -> WindowTick {
        let Some(track) = input.track else {
            return WindowTick::Close;
        };
        let overlay_repaint = input.overlay && (input.seconds - self.seconds).abs() > 1e-6;
        self.seconds = input.seconds;
        let showing = videotrack::showing(track, input.seconds);
        let path = showing.map_or_else(String::new, |s| (input.resolve_path)(&track.clips[s.clip as usize].path));
        let source_changed = path != self.shown_path;
        if source_changed {
            self.shown_path = path.clone();
            self.info_has_video = !path.is_empty() && input.info_has_video;
            self.frames = -1;
        }
        let title = window_title(input.track_title, showing.map(|_| path.as_str()));
        let rename = title != input.current_title;
        let (request, publish, clear_image) = if showing.is_some() && self.info_has_video {
            let publish = input.image_changed || self.frames != input.frame_count as i64;
            if publish {
                self.frames = input.frame_count as i64;
                self.image_valid = true;
            }
            self.message.clear();
            (Some((showing.unwrap().file_seconds, input.playing)), publish, false)
        } else {
            let msg = window_message(showing.is_some(), track.muted, input.path_exists, &path, input.cannot_read);
            let clear_image = self.image_valid || msg != self.message;
            if clear_image {
                self.image_valid = false;
                self.message = msg;
            }
            (None, false, clear_image)
        };
        let burn_in = if input.burn_in {
            lynx_core::videotime::format_seconds(input.burn_in_seconds, input.rate)
        } else {
            String::new()
        };
        let burn_in_repaint = burn_in != self.timecode;
        self.timecode = burn_in.clone();
        WindowTick::Tick(WindowTickEffects {
            overlay_repaint,
            source_changed,
            source_path: if source_changed && self.info_has_video { path } else { String::new() },
            size_decoder: source_changed,
            request,
            publish,
            clear_image,
            message: self.message.clone(),
            title,
            rename,
            burn_in,
            burn_in_repaint,
        })
    }
}

// The video window's own state and menu (`VideoWindow::showMenu`, the surface's mouse): the
// keep-aspect flag, always-on-top and full-screen toggles, and the size entries. The window
// dressing (border and title bar in the size) stays with the host behind [`window_size_menu`].

/// What applying a video-window menu entry does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowMenuEffect {
    /// Nothing (a label, a separator, a disabled size entry, another menu's action).
    None,
    /// Flip the song's burn-in timecode (the host edits the song).
    ToggleBurnIn,
    /// Keep-aspect-ratio is now this (the host repaints the surface).
    KeepAspect(bool),
    /// Always-on-top is now this.
    AlwaysOnTop(bool),
    /// Full screen is now this.
    FullScreen(bool),
    /// Leave full screen (if in it) and size the window's content to this.
    Resize { content: (i32, i32), exit_full_screen: bool },
}

/// The video window's toggle state (`surface.keepAspect`, the window's always-on-top and
/// full-screen flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoWindowState {
    keep_aspect: bool,
    always_on_top: bool,
    full_screen: bool,
}

impl Default for VideoWindowState {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoWindowState {
    pub fn new() -> Self {
        Self { keep_aspect: true, always_on_top: false, full_screen: false }
    }

    pub fn keep_aspect(&self) -> bool {
        self.keep_aspect
    }

    pub fn always_on_top(&self) -> bool {
        self.always_on_top
    }

    pub fn full_screen(&self) -> bool {
        self.full_screen
    }

    /// The window's menu (`showMenu`) as data: `burn_in` is the song's, the size entries are
    /// enabled with a known video width.
    pub fn menu(&self, burn_in: bool, info_w: i32) -> Vec<MenuEntry> {
        let mut out = vec![
            MenuEntry { label: "Burn-in timecode".into(), action: MenuAction::ToggleBurnIn, ticked: burn_in, enabled: true },
            MenuEntry { label: "Keep aspect ratio".into(), action: MenuAction::ToggleKeepAspect, ticked: self.keep_aspect, enabled: true },
            MenuEntry { label: "Always on top".into(), action: MenuAction::ToggleAlwaysOnTop, ticked: self.always_on_top, enabled: true },
            MenuEntry { label: "Full screen".into(), action: MenuAction::ToggleFullScreen, ticked: self.full_screen, enabled: true },
            entry("", MenuAction::Separator),
        ];
        for pct in [50, 100, 200] {
            out.push(MenuEntry {
                label: format!("Video size {pct}%"),
                action: MenuAction::SetVideoSize(pct),
                ticked: false,
                enabled: info_w > 0,
            });
        }
        out
    }

    /// Applies a menu entry (`showMenu`'s lambdas): the toggles flip, a size entry leaves full
    /// screen and reports the content size.
    pub fn apply_menu_action(&mut self, action: &MenuAction, info_w: i32, info_h: i32, dpi: f64) -> WindowMenuEffect {
        match action {
            MenuAction::ToggleBurnIn => WindowMenuEffect::ToggleBurnIn,
            MenuAction::ToggleKeepAspect => {
                self.keep_aspect = !self.keep_aspect;
                WindowMenuEffect::KeepAspect(self.keep_aspect)
            }
            MenuAction::ToggleAlwaysOnTop => {
                self.always_on_top = !self.always_on_top;
                WindowMenuEffect::AlwaysOnTop(self.always_on_top)
            }
            MenuAction::ToggleFullScreen => {
                self.full_screen = !self.full_screen;
                WindowMenuEffect::FullScreen(self.full_screen)
            }
            MenuAction::SetVideoSize(pct) => {
                if info_w <= 0 {
                    return WindowMenuEffect::None;
                }
                let exit_full_screen = self.full_screen;
                self.full_screen = false;
                WindowMenuEffect::Resize { content: window_size_menu(info_w, info_h, dpi, *pct), exit_full_screen }
            }
            _ => WindowMenuEffect::None,
        }
    }

    /// The surface's double-click (`Surface::mouseDoubleClick`): toggles full screen when the
    /// surface has its window; the new state, or `None` without an owner.
    pub fn surface_double_click(&mut self, owner_present: bool) -> Option<bool> {
        if !owner_present {
            return None;
        }
        self.full_screen = !self.full_screen;
        Some(self.full_screen)
    }
}

/// The surface's mouse press (`Surface::mouseDown`): a popup press with an owner shows the
/// window's menu.
pub fn window_surface_show_menu(owner_present: bool, popup_menu: bool) -> bool {
    owner_present && popup_menu
}

/// The timecode ruler's label spacing: the first step (frames, then seconds, then minutes) whose
/// on-screen width is at least 90 px; an hour when none is.
pub fn timecode_label_step(px_per_second: f64, fps: f64) -> f64 {
    let frame = 1.0 / if fps > 0.0 { fps } else { 25.0 };
    for s in [
        frame,
        2.0 * frame,
        5.0 * frame,
        10.0 * frame,
        0.5,
        1.0,
        2.0,
        5.0,
        10.0,
        15.0,
        30.0,
        60.0,
        120.0,
        300.0,
        600.0,
        900.0,
        1800.0,
        3600.0,
    ] {
        if s * px_per_second >= 90.0 {
            return s;
        }
    }
    3600.0
}

/// The width of one thumbnail in a clip's body: the strip's aspect at the body's height, at least 8 px.
pub fn thumbnail_tile_width(strip_w: i32, strip_h: i32, body_h: i32) -> i32 {
    if strip_w <= 0 || strip_h <= 0 {
        return 8;
    }
    ((strip_w as f64 * body_h as f64 / strip_h as f64).round() as i32).max(8)
}

/// The first thumbnail slot that is visible: the slots align to the clip's start.
pub fn first_visible_thumbnail(body_x: i32, lane_x: i32, tile_w: i32) -> i32 {
    if tile_w <= 0 {
        return 0;
    }
    // i64: the difference of two i32 can leave i32 (and overflow it).
    ((lane_x as i64 - body_x as i64) / tile_w as i64).clamp(0, i32::MAX as i64) as i32
}

/// The track header's second line: "empty" or the clip count (the C++ has no singular form).
pub fn clip_count_text(clips: usize) -> String {
    if clips == 0 {
        "empty".to_string()
    } else {
        format!("{clips} clips")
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

/// The lanes' in-flight drag (`drag`, `dragTrack`, `dragClip`, `dragStartHeight`, `grabOffset`):
/// a press clears the drag first, a drag action starts its drag, and `mouseUp` clears the drag
/// and both indices. `mouseDrag`'s edits stay in [`drag_edit`]; a clip move's new index comes
/// back through [`LanesDrag::drag_moved_clip`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanesDrag {
    drag: Drag,
    track: i32,
    clip: i32,
    start_height: i32,
    grab_offset: f64,
}

impl Default for LanesDrag {
    fn default() -> Self {
        Self::new()
    }
}

impl LanesDrag {
    pub fn new() -> Self {
        Self { drag: Drag::None, track: -1, clip: -1, start_height: 0, grab_offset: 0.0 }
    }

    pub fn drag(&self) -> Drag {
        self.drag
    }

    pub fn track(&self) -> i32 {
        self.track
    }

    pub fn clip(&self) -> i32 {
        self.clip
    }

    pub fn start_height(&self) -> i32 {
        self.start_height
    }

    pub fn grab_offset(&self) -> f64 {
        self.grab_offset
    }

    /// `mouseDown`'s drag state for its decision: the drag clears, then a divider drag takes the
    /// view height and a clip drag its track, clip and grab offset. Other actions start no drag
    /// (the track and clip stay stale, as in the C++).
    pub fn press(&mut self, action: &MouseAction) {
        self.drag = Drag::None;
        match action {
            MouseAction::BeginDividerDrag { start_height } => {
                self.drag = Drag::Divider;
                self.start_height = *start_height;
            }
            MouseAction::BeginDrag { drag, track, clip, grab_offset } => {
                self.drag = *drag;
                self.track = *track;
                self.clip = *clip;
                self.grab_offset = *grab_offset;
            }
            _ => {}
        }
    }

    /// `mouseDrag`'s move result: a non-negative new clip index becomes the drag clip.
    pub fn drag_moved_clip(&mut self, new_index: i32) {
        if new_index >= 0 {
            self.clip = new_index;
        }
    }

    /// `mouseUp`: no drag, no track, no clip.
    pub fn mouse_up(&mut self) {
        self.drag = Drag::None;
        self.track = -1;
        self.clip = -1;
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
    /// A menu separator: shown, never runs.
    Separator,
    ToggleKeepAspect,
    ToggleAlwaysOnTop,
    ToggleFullScreen,
    /// A "Video size N%" entry (the percentage).
    SetVideoSize(i32),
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

/// The lane menu's clip actions (`showMenu`): split / move the clip at the play position
/// (snapped to a frame), each only on a track that exists.
pub fn split_clip_at_playhead(song: &mut Song, track: i32, clip: i32, playhead_seconds: f64) -> bool {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return false;
    }
    let split = videotrack::snap_to_frame(&song.video, playhead_seconds);
    let uid = lynx_core::song::session_ids::next(song);
    videotrack::split_clip(&mut song.video_tracks[track as usize], clip, split, uid)
}

/// Move a clip's start to the play position (snapped to a frame); the moved clip's new index,
/// or -1 without such a track/clip.
pub fn move_clip_start_to_playhead(song: &mut Song, track: i32, clip: i32, playhead_seconds: f64) -> i32 {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return -1;
    }
    let start = videotrack::snap_to_frame(&song.video, playhead_seconds);
    videotrack::move_clip(&mut song.video_tracks[track as usize], clip, start)
}

/// The clip-start timecode box's initial text: the clip's start on the timecode clock.
pub fn clip_start_timecode_text(settings: &VideoSettings, clip_start: f64) -> String {
    lynx_core::videotime::format_seconds(videotrack::timecode_of(settings, clip_start), &settings.rate)
}

/// Accepting the clip-start timecode box: the typed timecode as a song time (never before 0)
/// moves the clip; cancelled, unparseable, or a stale track/clip index: no edit.
pub fn accept_clip_start_timecode(song: &mut Song, track: i32, clip: i32, typed: &str, ok: bool) -> bool {
    if !ok {
        return false;
    }
    let Some(tc) = lynx_core::videotime::parse_seconds(typed, &song.video.rate) else {
        return false;
    };
    let start = videotrack::song_of(&song.video, tc).max(0.0);
    if track < 0 || track as usize >= song.video_tracks.len() {
        return false;
    }
    let t = &mut song.video_tracks[track as usize];
    if clip < 0 || clip as usize >= t.clips.len() {
        return false;
    }
    videotrack::move_clip(t, clip, start) >= 0
}

/// The lane menu's Delete: the clip removed from its track.
pub fn delete_video_clip(song: &mut Song, track: i32, clip: i32) -> bool {
    if track < 0 || track as usize >= song.video_tracks.len() {
        return false;
    }
    let clips = &mut song.video_tracks[track as usize].clips;
    if clip < 0 || clip as usize >= clips.len() {
        return false;
    }
    clips.remove(clip as usize);
    true
}

/// Add a video track (the lane menu's "Add a video track").
pub fn add_video_track(song: &mut Song) {
    song.video_tracks.push(VideoTrack::default());
}

/// The frame-rate menu: the chosen rate, no longer following the video's.
pub fn set_frame_rate(settings: &mut VideoSettings, rate: Rate) {
    settings.rate = rate;
    settings.rate_from_video = false;
}

/// The start-timecode box's initial text: the song start's own timecode.
pub fn start_timecode_text(settings: &VideoSettings) -> String {
    lynx_core::videotime::format_seconds(settings.start_timecode, &settings.rate)
}

/// Accepting the start-timecode box: a parsed, non-negative timecode becomes the song start;
/// cancelled, unparseable, or negative: no edit.
pub fn accept_start_timecode(settings: &mut VideoSettings, typed: &str, ok: bool) -> bool {
    if !ok {
        return false;
    }
    match lynx_core::videotime::parse_seconds(typed, &settings.rate) {
        Some(tc) if !(tc < 0.0) => {
            settings.start_timecode = tc;
            true
        }
        _ => false,
    }
}

/// The timecode-ruler menu toggle.
pub fn toggle_timecode_ruler(settings: &mut VideoSettings) {
    settings.show_timecode_ruler = !settings.show_timecode_ruler;
}

/// The burn-in menu toggle.
pub fn toggle_burn_in(settings: &mut VideoSettings) {
    settings.burn_in = !settings.burn_in;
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

// ---------------------------------------------------------------------------------------------------------------
// The lanes view's remaining state decisions (`playheadSeconds`, `secondsAt` / `xOf`, `showWindow` /
// `syncWindows`, `visibilityChanged`, `timerCallback`, `waitForThumbnails`, `mouseMove` / `mouseExit`,
// `importVideo` / `chooseAndImport`): the Playlist, engine, windows and threads stay with the host; these
// are the choices they make with the values handed in.

/// `playheadSeconds`: the song time of the (rounded, non-negative) playhead tick.
pub fn playhead_seconds(song: &Song, playhead_ticks: f64) -> f64 {
    song.seconds_for_ticks(playhead_ticks.max(0.0).round() as i64)
}

/// `VideoLanesView::secondsAt`: the song time at a lane x (never before the song's start).
pub fn seconds_at(map: &TempoMap, x: i32, x_to_tick: impl Fn(i32) -> f64) -> f64 {
    map.seconds(x_to_tick(x).max(0.0))
}

/// `VideoLanesView::xOf`: the lane x of a song time (floored, as the C++ cast after `floor`).
pub fn x_of(map: &TempoMap, seconds: f64, tick_to_x: impl Fn(f64) -> f64) -> i32 {
    tick_to_x(map.ticks(seconds)).floor() as i32
}

/// What `showWindow` does for a track: bring its window front, open a new one, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowWindow {
    Front,
    Open,
    Invalid,
}

/// `showWindow`'s choice over the open windows (`open_tracks`, by track index) for `track_count` tracks.
pub fn show_window_decision(open_tracks: &[i32], track: i32, track_count: usize) -> ShowWindow {
    if open_tracks.contains(&track) {
        ShowWindow::Front
    } else if track < 0 || track as usize >= track_count {
        ShowWindow::Invalid
    } else {
        ShowWindow::Open
    }
}

/// `syncWindows`: close the windows of tracks that no longer exist; returns the closed tracks, in order.
pub fn sync_windows(open_tracks: &mut Vec<i32>, track_count: usize) -> Vec<i32> {
    let mut closed = Vec::new();
    let mut kept = Vec::with_capacity(open_tracks.len());
    for t in open_tracks.drain(..) {
        if t >= track_count as i32 {
            closed.push(t);
        } else {
            kept.push(t);
        }
    }
    *open_tracks = kept;
    closed
}

/// What `visibilityChanged` does with the lanes' 30 Hz timer (round 190rn: only while shown).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanesTimerVisibility {
    /// `startTimerHz(30)` and one `timerCallback` now.
    StartAndTick,
    Stop,
}

pub fn lanes_timer_visibility(visible: bool) -> LanesTimerVisibility {
    if visible {
        LanesTimerVisibility::StartAndTick
    } else {
        LanesTimerVisibility::Stop
    }
}

/// One `timerCallback`'s repaint decision: the playhead strip to repaint, and a full repaint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanesTick {
    pub playhead_rect: Option<crate::video_player_view::Rect>,
    pub repaint_all: bool,
}

/// `timerCallback`'s state: the last playhead x and whether thumbnails were pending last tick.
#[derive(Clone, Copy, Debug)]
pub struct LanesTimer {
    last_playhead_x: i32,
    thumbs_were_pending: bool,
}

impl LanesTimer {
    pub fn new() -> Self {
        Self { last_playhead_x: -1, thumbs_were_pending: false }
    }

    /// One tick: `playhead_tick` is the Playlist's (negative: no playhead), `thumbs_pending` whether
    /// any thumbnail strip is still being made.
    pub fn tick(
        &mut self,
        playhead_tick: Option<f64>,
        tick_to_x: impl Fn(f64) -> f64,
        height: i32,
        thumbs_pending: bool,
    ) -> LanesTick {
        let x = playhead_tick.filter(|t| *t >= 0.0).map_or(-1, |t| tick_to_x(t) as i32);
        let rect = if x != self.last_playhead_x {
            let r = crate::video_player_view::Rect::new(
                x.min(self.last_playhead_x) - 2,
                0,
                (x - self.last_playhead_x).abs() + 5,
                height,
            );
            self.last_playhead_x = x;
            Some(r)
        } else {
            None
        };
        let repaint_all = thumbs_pending || self.thumbs_were_pending;
        self.thumbs_were_pending = thumbs_pending;
        LanesTick { playhead_rect: rect, repaint_all }
    }
}

/// Whether any thumbnail strip is still being made (`waitForThumbnails` / `timerCallback`).
pub fn thumbs_pending(done: &[bool]) -> bool {
    done.iter().any(|d| !*d)
}

/// One `waitForThumbnails` loop step (it sleeps 20 ms between checks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbWait {
    Ready,
    Sleep,
    Timeout,
}

/// The step's verdict: ready whenever nothing is pending (checked first, even past the deadline),
/// else timed out once past `timeout_ms` (strictly), else keep waiting.
pub fn thumb_wait_step(pending: bool, elapsed_ms: f64, timeout_ms: f64) -> ThumbWait {
    if !pending {
        ThumbWait::Ready
    } else if elapsed_ms > timeout_ms {
        ThumbWait::Timeout
    } else {
        ThumbWait::Sleep
    }
}

/// `mouseMove`'s hover update: the new hover and whether it changed (only then does the C++ repaint).
pub fn hover_next(prev: Hit, next: Hit) -> (Hit, bool) {
    (next, prev.track != next.track || prev.clip != next.clip || prev.part != next.part)
}

/// `mouseExit`'s hover reset (the C++'s default `Hit{}`: no track, no clip).
pub fn exit_hover() -> Hit {
    Hit { track: -1, clip: -1, part: Part::None }
}

/// `importVideo`'s gate before its model edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportVideoDecision {
    /// The file does not exist: nothing happens.
    MissingFile,
    /// No decoder could read a video in it: the warning text (file name, then why).
    NoVideo { warning: String },
    Import,
}

pub fn import_video_decision(exists: bool, has_video: bool, full_path: &str, cannot_read: &str) -> ImportVideoDecision {
    if !exists {
        ImportVideoDecision::MissingFile
    } else if !has_video {
        ImportVideoDecision::NoVideo { warning: format!("{}\n\n{cannot_read}", file_name(full_path)) }
    } else {
        ImportVideoDecision::Import
    }
}

/// `chooseAndImport`'s import position: the playhead in song mode, the song's start otherwise.
pub fn choose_import_seconds(song_mode: bool, playhead: f64) -> f64 {
    if song_mode {
        playhead
    } else {
        0.0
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
    fn thumbnail_plan_and_frame_times() {
        assert_eq!(thumb_plan(false, 10.0, 1920, 1080), None);
        assert_eq!(thumb_plan(true, 0.0, 1920, 1080), None);
        assert_eq!(thumb_plan(true, 10.0, 0, 1080), None);
        assert_eq!(thumb_plan(true, 10.0, 1920, 0), None);
        // 54 px tall, the aspect kept, clamped to 24..128 and made even
        let wide = thumb_plan(true, 600.0, 1920, 1080).unwrap();
        assert_eq!((wide.width, wide.height), (96, 54));
        assert_eq!((wide.interval, wide.count), (2.0, 300));
        assert_eq!(thumb_plan(true, 10.0, 1080, 1080).unwrap().width, 54);
        assert_eq!(thumb_plan(true, 10.0, 1000, 1000).unwrap().width, 54);
        assert_eq!(thumb_plan(true, 10.0, 1920, 10800).unwrap().width, 24);
        assert_eq!(thumb_plan(true, 10.0, 300, 1000).unwrap().width, 24);
        assert_eq!(thumb_plan(true, 10.0, 10800, 1080).unwrap().width, 128);
        assert_eq!(thumb_plan(true, 10.0, 5000, 1000).unwrap().width, 128);
        // an odd width loses its last pixel
        assert_eq!(thumb_plan(true, 10.0, 540, 1080).unwrap().width, 26);
        // one per 0.5 s up to 150 s, then at most 300
        assert_eq!((thumb_plan(true, 10.0, 16, 9).unwrap().interval, thumb_plan(true, 10.0, 16, 9).unwrap().count), (0.5, 20));
        assert_eq!(thumb_plan(true, 100.0, 16, 9).unwrap().count, 200);
        assert_eq!(thumb_plan(true, 150.0, 16, 9).unwrap().count, 300);
        assert_eq!(thumb_plan(true, 0.4, 16, 9).unwrap().count, 1); // a tiny video still gets one
        let long = thumb_plan(true, 600.0, 16, 9).unwrap();
        assert_eq!((long.interval, long.count), (2.0, 300));

        let plan = thumb_plan(true, 10.0, 1920, 1080).unwrap();
        assert_eq!(thumb_frame_time(&plan, 0, 25.0), 0.25);
        assert_eq!(thumb_frame_time(&plan, 19, 25.0), 9.75); // the middle of the interval
        assert_eq!(thumb_frame_time(&plan, 20, 25.0), 10.0 - 1.0 / 25.0); // then a frame short of the end
        assert_eq!(thumb_frame_time(&plan, 100, 25.0), 10.0 - 1.0 / 25.0);
        assert_eq!(thumb_frame_time(&plan, 3, 10.0), 1.75);
        assert_eq!(thumb_frame_time(&plan, 0, 0.0), 0.25); // no rate: 30 fps
        assert_eq!(thumb_frame_time(&plan, 0, 1.0), 0.25); // 1 fps is no rate either
        assert_eq!(THUMB_STRIDES, [8, 4, 2, 1]);
        assert_eq!(
            thumb_ffmpeg_args("ffmpeg", "/v/a.mp4", &plan),
            [
                "ffmpeg", "-nostdin", "-v", "quiet", "-i", "/v/a.mp4", "-an", "-sn", "-vf", "fps=1/0.500000,scale=96:54",
                "-pix_fmt", "bgra", "-f", "rawvideo", "-",
            ]
        );
    }

    #[test]
    fn thumbnail_lookup_takes_the_nearest_earlier_first() {
        let valid = [false, true, true, false];
        assert_eq!(thumb_at(1.0, &valid, 0.2), Some(1));
        assert_eq!(thumb_at(1.0, &valid, 1.6), Some(1));
        assert_eq!(thumb_at(1.0, &valid, 2.6), Some(2));
        assert_eq!(thumb_at(1.0, &valid, 10.0), Some(2)); // clamped to the last, then earlier
        assert_eq!(thumb_at(1.0, &[true, false, true], 1.9), Some(0)); // earlier before later
        assert_eq!(thumb_at(1.0, &[false, false], 0.0), None);
        assert_eq!(thumb_at(1.0, &[false, false], 100.0), None);
        assert_eq!(thumb_at(1.0, &[true], -5.0), Some(0)); // clamped to the first
        assert_eq!(thumb_at(1.0, &[true, false, false], 100.0), Some(0)); // clamped, then earlier
        assert_eq!(thumb_at(1.0, &[false, false, true], 0.0), Some(2)); // later when nothing earlier
        assert_eq!(thumb_at(1.0, &[], 0.0), None);
    }

    #[test]
    fn thumb_strip_cache_creates_once_per_path() {
        // `thumbsFor`: first ask creates the strip (and schedules makeThumbs), later
        // asks return the same strip and schedule nothing; a fresh strip starts at
        // interval 1.0, no size, nothing ready, not done (the C++ defaults)
        let mut cache = ThumbStripCache::default();
        assert!(cache.is_empty());
        assert_eq!(cache.get("/v/a.mp4"), None);
        assert_eq!(cache.get_mut("/v/a.mp4"), None);
        let (strip, created) = cache.strip_for("/v/a.mp4");
        assert!(created);
        assert_eq!(*strip, ThumbStrip { interval: 1.0, width: 0, height: 0, ready: 0, done: false });
        let (strip, created) = cache.strip_for("/v/a.mp4");
        assert!(!created);
        assert_eq!(strip.interval, 1.0);
        // the makeThumbs job's writes land in the cached strip, seen by the next ask
        cache.get_mut("/v/a.mp4").unwrap().done = true;
        let (strip, created) = cache.strip_for("/v/a.mp4");
        assert!(!created && strip.done);
        // each path gets its own strip; the map iterates in sorted (std::map) order
        assert!(cache.strip_for("/v/c.mp4").1);
        assert!(cache.strip_for("/v/b.mp4").1);
        assert!(!cache.strip_for("/v/c.mp4").1);
        assert_eq!(cache.len(), 3);
        assert!(!cache.is_empty());
        assert_eq!(cache.paths(), ["/v/a.mp4", "/v/b.mp4", "/v/c.mp4"]);
        assert_eq!(cache.get("/v/b.mp4").unwrap().interval, 1.0);
    }

    #[test]
    fn cached_and_extracted_wav_names() {
        let (wav, check) = cached_wav_names("a", " (sound) ", "/v/a.mp4", 1000, 200);
        let key = format!("{:x}-{:x}-{:x}", hash64("/v/a.mp4"), 1000u64, 200u64);
        assert_eq!(wav, format!("a (sound) {:x}.wav", hash64(&key)));
        assert_eq!(check, wav.clone() + ".check");
        assert_eq!(cached_wav_names("a", " (sound) ", "/v/a.mp4", 1000, 200), (wav.clone(), check.clone()));
        assert_ne!(cached_wav_names("a", " (sound) ", "/v/a.mp4", 1001, 200).0, wav);
        assert_ne!(cached_wav_names("a", " (sound) ", "/v/a.mp4", 1000, 201).0, wav);
        assert_ne!(cached_wav_names("a", " (sound) ", "/v/b.mp4", 1000, 200).0, wav);
        assert_ne!(cached_wav_names("a", " ", "/v/a.mp4", 1000, 200).0, wav);
        assert_eq!(cached_wav_names("b", " ", "/v/a.mp4", 0, 0).0, format!("b {:x}.wav", hash64(&format!("{:x}-0-0", hash64("/v/a.mp4")))));

        let extracted = extract_audio_wav_name("a", "/v/a.mp4", 1000);
        assert_eq!(extracted, format!("a (audio) {}.wav", &format!("{:x}", hash64("/v/a.mp4"))[..8]));
        assert!(extracted.starts_with("a (audio) ") && extracted.ends_with(".wav"));
        let key = &extracted["a (audio) ".len()..extracted.len() - 4];
        assert_eq!(key.len(), 8);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        // only the first 8 characters of the key are shown: the path's hash (the C++ does the same)
        assert_eq!(extract_audio_wav_name("a", "/v/a.mp4", 1001), extracted);
        assert_ne!(extract_audio_wav_name("a", "/v/b.mp4", 1000), extracted);
        assert_eq!(hash64(""), 0xcbf2_9ce4_8422_2325);
        assert_ne!(hash64("a"), hash64("b"));
    }

    /// A fake `WavCacheHost`: files in a map, the sidecar check recomputed like the C++'s
    /// (prefix, then size, then hash), and counters for extract / reports.
    struct FakeWavHost {
        files: std::collections::BTreeMap<String, Vec<u8>>,
        meta: std::collections::BTreeMap<String, (i64, i64)>,
        dirs: Vec<String>,
        extract_calls: usize,
        data_loads: std::cell::Cell<usize>,
        extract_ok: bool,
        extract_writes: bool,
        write_sidecar_ok: bool,
        move_ok: bool,
        unreadable: bool,
        no_decoder: bool,
        reports: Vec<(String, CacheVerdict)>,
    }

    impl FakeWavHost {
        fn new() -> Self {
            Self {
                files: Default::default(),
                meta: Default::default(),
                dirs: vec![],
                extract_calls: 0,
                data_loads: std::cell::Cell::new(0),
                extract_ok: true,
                extract_writes: true,
                write_sidecar_ok: true,
                move_ok: true,
                unreadable: false,
                no_decoder: false,
                reports: vec![],
            }
        }
        fn source(&mut self, path: &str) {
            self.meta.insert(path.to_string(), (1000, 200));
            self.files.insert(path.to_string(), b"src".to_vec());
        }
        fn put(&mut self, path: &str, data: &[u8]) {
            self.files.insert(path.to_string(), data.to_vec());
        }
        fn wav_bytes() -> Vec<u8> {
            vec![b'x'; 100]
        }
        fn sidecar_for(data: &[u8]) -> String {
            format!("lynx-cache-check xxh3 {:016x} {}\n", hash64(std::str::from_utf8(data).unwrap_or("")), data.len())
        }
    }

    impl WavCacheHost for FakeWavHost {
        fn create_directory(&mut self, folder: &str) {
            self.dirs.push(folder.to_string());
        }
        fn source_mtime_ms_and_size(&self, path: &str) -> (i64, i64) {
            self.meta.get(path).copied().unwrap_or((0, 0))
        }
        fn exists_as_file(&self, path: &str) -> bool {
            self.files.contains_key(path)
        }
        fn file_size(&self, path: &str) -> i64 {
            self.files.get(path).map_or(0, |d| d.len() as i64)
        }
        fn load_file_as_data(&self, path: &str) -> Option<Vec<u8>> {
            self.data_loads.set(self.data_loads.get() + 1);
            if self.unreadable {
                return None;
            }
            self.files.get(path).cloned()
        }
        fn load_file_as_string(&self, path: &str) -> String {
            String::from_utf8_lossy(self.files.get(path).map_or(&[][..], |d| d)).into_owned()
        }
        fn delete_file(&mut self, path: &str) {
            self.files.remove(path);
        }
        fn replace_with_data(&mut self, path: &str, data: &[u8]) -> bool {
            if !self.write_sidecar_ok {
                return false;
            }
            self.put(path, data);
            true
        }
        fn move_file_to(&mut self, from: &str, to: &str) -> bool {
            if !self.move_ok {
                return false;
            }
            match self.files.remove(from) {
                Some(d) => {
                    self.files.insert(to.to_string(), d);
                    true
                }
                None => false,
            }
        }
        fn sidecar_matches(&self, sidecar: &str, data: &[u8]) -> CacheVerdict {
            if !sidecar.starts_with("lynx-cache-check xxh3 ") {
                return CacheVerdict::OldFormat;
            }
            let expected = Self::sidecar_for(data);
            if sidecar == expected {
                return CacheVerdict::Ok;
            }
            let size_of: fn(&str) -> &str = |s| s.rsplit(' ').next().unwrap_or("");
            if size_of(sidecar) != size_of(&expected) {
                return CacheVerdict::Truncated;
            }
            CacheVerdict::Mismatch
        }
        fn sidecar_text(&self, data: &[u8]) -> String {
            Self::sidecar_for(data)
        }
        fn report_rebuilt(&mut self, file: &str, why: CacheVerdict) {
            self.reports.push((file.to_string(), why));
        }
        fn extract_audio_to_wav(&mut self, _video: &str, wav: &str) -> bool {
            self.extract_calls += 1;
            if self.extract_writes {
                self.put(wav, &Self::wav_bytes());
            }
            self.extract_ok
        }
        fn extract_sound_file_to_wav(&mut self, file: &str, wav: &str) -> (bool, bool) {
            let ok = self.extract_audio_to_wav(file, wav);
            (ok, self.no_decoder)
        }
    }

    #[test]
    fn cached_wav_extracts_checks_once_and_rebuilds_on_failure() {
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        host.source("/v/a.mp4");
        // cold: extracted to the .part file, sidecar written, moved into place
        let wav = cache.sound_track_wav(&mut host, "/v/a.mp4").expect("made");
        let (name, check_name) = cached_wav_names("a", " (sound) ", "/v/a.mp4", 1000, 200);
        assert_eq!(wav, format!("video-audio/{name}"));
        assert_eq!(host.extract_calls, 1);
        assert!(host.files.contains_key(&format!("{wav}.check")));
        assert_eq!(check_name + "", format!("{name}.check"));
        assert!(!host.files.keys().any(|k| k.ends_with(".part.wav")));
        assert!(host.reports.is_empty());
        // checked this session: a corrupted sidecar is not even read again
        host.put(&format!("{wav}.check"), b"junk");
        assert_eq!(cache.sound_track_wav(&mut host, "/v/a.mp4").as_deref(), Some(wav.as_str()));
        assert_eq!(host.extract_calls, 1);
        assert!(host.reports.is_empty());
        // a changed source (new mtime) is a new name: extracted afresh
        host.meta.insert("/v/a.mp4".into(), (1001, 200));
        let wav2 = cache.sound_track_wav(&mut host, "/v/a.mp4").expect("made again");
        assert_ne!(wav2, wav);
        assert_eq!(host.extract_calls, 2);
        // a bad sidecar on an unchecked file: deleted, reported, rebuilt
        let mut cache2 = WavCache::new();
        let mut host2 = FakeWavHost::new();
        host2.source("/v/a.mp4");
        host2.put(&wav, &FakeWavHost::wav_bytes());
        host2.put(&format!("{wav}.check"), b"lynx-cache-check xxh3 0000000000000000 100\n");
        assert_eq!(cache2.sound_track_wav(&mut host2, "/v/a.mp4").as_deref(), Some(wav.as_str()));
        assert_eq!(host2.reports, vec![(wav.clone(), CacheVerdict::Mismatch)]);
        assert_eq!(CacheVerdict::Mismatch.describe(), "its content hash does not match: a changed byte");
        assert_eq!(host2.extract_calls, 1);
        // no sidecar at all: old format, rebuilt
        let mut cache3 = WavCache::new();
        let mut host3 = FakeWavHost::new();
        host3.source("/v/a.mp4");
        host3.put(&wav, &FakeWavHost::wav_bytes());
        cache3.sound_track_wav(&mut host3, "/v/a.mp4").unwrap();
        assert_eq!(host3.reports, vec![(wav.clone(), CacheVerdict::OldFormat)]);
        // unreadable data: reported unreadable and rebuilt
        let mut cache4 = WavCache::new();
        let mut host4 = FakeWavHost::new();
        host4.source("/v/a.mp4");
        host4.put(&wav, &FakeWavHost::wav_bytes());
        host4.unreadable = true;
        // the extract's temp file is unreadable too, so nothing can be made
        assert_eq!(cache4.sound_track_wav(&mut host4, "/v/a.mp4"), None);
        assert_eq!(host4.reports, vec![(wav.clone(), CacheVerdict::Unreadable)]);
        assert!(!host4.files.contains_key(&wav));
        // a good sidecar on an unchecked file: kept, no extract, no report
        let mut cache5 = WavCache::new();
        let mut host5 = FakeWavHost::new();
        host5.source("/v/a.mp4");
        host5.put(&wav, &FakeWavHost::wav_bytes());
        host5.put(&format!("{wav}.check"), FakeWavHost::sidecar_for(&FakeWavHost::wav_bytes()).as_bytes());
        assert_eq!(cache5.sound_track_wav(&mut host5, "/v/a.mp4").as_deref(), Some(wav.as_str()));
        assert_eq!(host5.extract_calls, 0);
        assert!(host5.reports.is_empty());
        // a 44-byte file is below the > 44 gate: not checked, not reported, replaced
        let mut cache6 = WavCache::new();
        let mut host6 = FakeWavHost::new();
        host6.source("/v/a.mp4");
        host6.put(&wav, &[b'x'; 44]);
        cache6.sound_track_wav(&mut host6, "/v/a.mp4").unwrap();
        assert!(host6.reports.is_empty());
        assert_eq!(host6.extract_calls, 1);
        assert_eq!(host6.file_size(&wav), 100);
    }

    #[test]
    fn cached_wav_failures_clean_up_the_temp_and_sidecar() {
        // extract fails
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        host.source("/v/a.mp4");
        host.extract_ok = false;
        assert_eq!(cache.sound_track_wav(&mut host, "/v/a.mp4"), None);
        assert!(!host.files.keys().any(|k| k.contains(".part") || k.ends_with(".check")));
        // extract claims success but writes nothing: the temp cannot be read
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        host.source("/v/a.mp4");
        host.extract_writes = false;
        assert_eq!(cache.sound_track_wav(&mut host, "/v/a.mp4"), None);
        assert!(!host.files.keys().any(|k| k.contains(".part") || k.ends_with(".check")));
        // the sidecar cannot be written
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        host.source("/v/a.mp4");
        host.write_sidecar_ok = false;
        assert_eq!(cache.sound_track_wav(&mut host, "/v/a.mp4"), None);
        assert!(!host.files.keys().any(|k| k.contains(".part") || k.ends_with(".check")));
        // the temp cannot be moved into place (the just-written sidecar goes too)
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        host.source("/v/a.mp4");
        host.move_ok = false;
        assert_eq!(cache.sound_track_wav(&mut host, "/v/a.mp4"), None);
        assert!(!host.files.keys().any(|k| k.contains(".part") || k.ends_with(".check")));
    }

    #[test]
    fn sound_file_wav_reports_once_per_file_and_reason() {
        let mut cache = WavCache::new();
        let mut host = FakeWavHost::new();
        // a missing source: no extract, no report
        assert_eq!(cache.sound_file_wav(&mut host, "/m/gone.m4a"), None);
        assert_eq!(host.extract_calls, 0);
        // present but undecodable, and no decoder: told once with the ffmpeg notice
        host.source("/m/take.m4a");
        host.extract_ok = false;
        host.no_decoder = true;
        assert_eq!(cache.sound_file_wav(&mut host, "/m/take.m4a"), None);
        let p = cache.sound_file_problem("/m/take.m4a", true);
        assert_eq!(p, None); // sound_file_wav already told it
        let mut cache2 = WavCache::new();
        let p = cache2.sound_file_problem("/m/take.m4a", true).expect("told");
        assert_eq!(p.id, "sample.decoder./m/take.m4a");
        assert_eq!(p.text, "take.m4a needs ffmpeg to play here");
        assert_eq!(p.detail, "Install ffmpeg (free), then load the file again.");
        assert_eq!(p.action_text, "How to install");
        assert_eq!(p.action_message, crate::video_media::sound_file_message("take.m4a", true));
        assert_eq!(cache2.sound_file_problem("/m/take.m4a", true), None);
        // the other reason is a different telling, with the plain message and no action
        let p = cache2.sound_file_problem("/m/take.m4a", false).expect("told");
        assert_eq!(p.text, crate::video_media::sound_file_message("take.m4a", false));
        assert_eq!((p.detail.as_str(), p.action_text.as_str(), p.action_message.as_str()), ("", "", ""));
        // a successful decode tells nothing: the same problem still reports afterwards
        let mut cache3 = WavCache::new();
        let mut host3 = FakeWavHost::new();
        host3.source("/m/ok.m4a");
        let wav = cache3.sound_file_wav(&mut host3, "/m/ok.m4a").expect("made");
        assert!(wav.starts_with("decoded-audio/ok "));
        assert!(cache3.sound_file_problem("/m/ok.m4a", false).is_some());
    }

    #[test]
    fn wav_cache_decisions_property() {
        use crate::test_util::Rng;
        let mut rng = Rng::new(0x51ab_ca11);
        for case in 0..400 {
            let stem = format!("s{}", rng.below(5));
            let source = format!("/v/{stem}.mp4");
            let suffix = [" (sound) ", " ", " (audio) ", ""][rng.usize_below(4)];
            let folder = ["video-audio", "decoded-audio", "cache/x", "f/"][rng.usize_below(4)];
            let mtime = rng.below(101_000) as i64 - 1000;
            let size = rng.below(100_000) as i64;
            let (wav_name, _) = cached_wav_names(&stem, suffix, &source, mtime, size);
            let wav = join_path(folder, &wav_name);
            let check = format!("{wav}.check");
            let data: Vec<u8> = (0..45 + rng.usize_below(255)).map(|_| b'a' + rng.below(26) as u8).collect();
            let extracted = FakeWavHost::wav_bytes();
            // pre-existing cache state: 0 absent, 1 at/below the gate, 2 good sidecar,
            // 3 wrong hash, 4 wrong size, 5 no sidecar, 6 garbage sidecar, 7 empty file
            let pre = rng.below(8);
            let (pre_verdict, pre_check): (Option<CacheVerdict>, Option<Vec<u8>>) = match pre {
                2 => (Some(CacheVerdict::Ok), Some(FakeWavHost::sidecar_for(&data).into_bytes())),
                3 => {
                    let mut s = FakeWavHost::sidecar_for(&data);
                    let i = s.find("xxh3 ").unwrap() + 5;
                    s.replace_range(i..=i, if s.as_bytes()[i] == b'0' { "1" } else { "0" });
                    (Some(CacheVerdict::Mismatch), Some(s.into_bytes()))
                }
                4 => {
                    let s = FakeWavHost::sidecar_for(&data);
                    (Some(CacheVerdict::Truncated), Some(s.replace(&format!(" {}\n", data.len()), &format!(" {}\n", data.len() + 7)).into_bytes()))
                }
                5 => (Some(CacheVerdict::OldFormat), None),
                6 => (Some(CacheVerdict::OldFormat), Some(b"junk\n".to_vec())),
                _ => (None, None),
            };
            let gate = matches!(pre, 2..=6);
            let extract_ok = rng.below(4) != 0;
            let extract_writes = rng.below(4) != 0;
            let sidecar_ok = rng.below(5) != 0;
            let move_ok = rng.below(5) != 0;
            let unreadable = rng.below(8) == 0;
            let mut host = FakeWavHost::new();
            host.source(&source);
            host.meta.insert(source.clone(), (mtime, size));
            match pre {
                1 => host.put(&wav, &data[..rng.usize_below(45)]),
                7 => host.put(&wav, b""),
                2..=6 => host.put(&wav, &data),
                _ => {}
            }
            if let Some(c) = &pre_check {
                host.put(&check, c);
            }
            host.extract_ok = extract_ok;
            host.extract_writes = extract_writes;
            host.write_sidecar_ok = sidecar_ok;
            host.move_ok = move_ok;
            host.unreadable = unreadable;
            let made = extract_ok && extract_writes && !unreadable && sidecar_ok && move_ok;
            let verdict = if unreadable { CacheVerdict::Unreadable } else { pre_verdict.unwrap_or(CacheVerdict::Ok) };
            let gate_pass = gate && pre == 2 && !unreadable;
            let expected = if gate_pass || made { Some(wav.clone()) } else { None };
            let mut cache = WavCache::new();
            let got = cache.cached_wav(&mut host, &source, folder, suffix, &mut |h, s, t| h.extract_audio_to_wav(s, t));
            let ctx = format!("case {case} pre={pre} ok={extract_ok} writes={extract_writes} side={sidecar_ok} mv={move_ok} un={unreadable}");
            assert_eq!(got, expected, "{ctx}");
            assert_eq!(host.dirs, vec![folder.to_string()], "{ctx}");
            assert_eq!(host.extract_calls, if gate_pass { 0 } else { 1 }, "{ctx}");
            let want_reports: Vec<(String, CacheVerdict)> = if gate && !gate_pass { vec![(wav.clone(), verdict)] } else { vec![] };
            assert_eq!(host.reports, want_reports, "{ctx}");
            assert_eq!(host.data_loads.get(), (gate as usize) + (extract_ok && !gate_pass) as usize, "{ctx}");
            if gate_pass {
                assert_eq!(host.files.get(&wav).unwrap(), &data, "{ctx}");
                assert_eq!(host.files.get(&check).unwrap(), pre_check.as_ref().unwrap(), "{ctx}");
            } else if expected.is_some() {
                assert_eq!(host.files.get(&wav).unwrap(), &extracted, "{ctx}");
                assert_eq!(host.files.get(&check).unwrap(), &FakeWavHost::sidecar_for(&extracted).into_bytes(), "{ctx}");
            } else {
                assert!(!host.files.contains_key(&check), "{ctx}: sidecar cleaned up");
                if gate || pre == 0 {
                    assert!(!host.files.contains_key(&wav), "{ctx}: wav absent");
                } else {
                    assert!(host.files.contains_key(&wav), "{ctx}: below-gate wav untouched");
                }
            }
            assert!(!host.files.keys().any(|k| k.ends_with(".part.wav")), "{ctx}: no temp left");
            // a made/kept wav is checked once: corrupting its sidecar changes nothing
            if let Some(w) = &got {
                let (calls, loads) = (host.extract_calls, host.data_loads.get());
                host.put(&format!("{w}.check"), b"junk");
                assert_eq!(cache.cached_wav(&mut host, &source, folder, suffix, &mut |h, s, t| h.extract_audio_to_wav(s, t)).as_deref(), Some(w.as_str()), "{ctx} reuse");
                assert_eq!((host.extract_calls, host.data_loads.get()), (calls, loads), "{ctx} reuse loads");
                assert_eq!(host.reports.len(), want_reports.len(), "{ctx} reuse reports");
            }
        }
    }

    #[test]
    fn wav_cache_notice_and_sound_file_property() {
        use crate::test_util::Rng;
        let mut rng = Rng::new(0x5eed_0b1e);
        // once per (file, reason): first telling wins, other reason/file is new
        let mut cache = WavCache::new();
        let mut told: std::collections::HashSet<(String, bool)> = Default::default();
        for _ in 0..300 {
            let path = format!("/d{}/f{}.m4a", rng.below(3), rng.below(4));
            let no_decoder = rng.below(2) == 0;
            let got = cache.sound_file_problem(&path, no_decoder);
            if told.insert((path.clone(), no_decoder)) {
                let name = file_name(&path);
                let p = got.expect("first telling");
                assert_eq!(p.id, format!("sample.decoder.{path}"));
                assert_eq!(p.text, if no_decoder { format!("{name} needs ffmpeg to play here") } else { crate::video_media::sound_file_message(name, false) });
                assert_eq!(p.detail, if no_decoder { "Install ffmpeg (free), then load the file again." } else { "" });
                assert_eq!(p.action_text, if no_decoder { "How to install" } else { "" });
                assert_eq!(p.action_message, if no_decoder { crate::video_media::sound_file_message(name, true) } else { String::new() });
            } else {
                assert_eq!(got, None);
            }
        }
        // sound_file_wav: the telling follows exactly the failure (retries extract, tells once)
        for case in 0..200 {
            let path = format!("/m/t{}.m4a", rng.below(3));
            let exists = rng.below(4) != 0;
            let extract_ok = rng.below(4) != 0;
            let sidecar_ok = rng.below(5) != 0;
            let move_ok = rng.below(5) != 0;
            let no_decoder = rng.below(2) == 0;
            let unreadable = rng.below(8) == 0;
            let mut host = FakeWavHost::new();
            if exists {
                host.source(&path);
            }
            host.extract_ok = extract_ok;
            host.write_sidecar_ok = sidecar_ok;
            host.move_ok = move_ok;
            host.no_decoder = no_decoder;
            host.unreadable = unreadable;
            let made = exists && extract_ok && !unreadable && sidecar_ok && move_ok;
            let mut cache = WavCache::new();
            let got = cache.sound_file_wav(&mut host, &path);
            assert_eq!(got.is_some(), made, "case {case} exists={exists} ok={extract_ok} un={unreadable}");
            if made {
                assert!(got.unwrap().starts_with("decoded-audio/"), "case {case}");
            }
            assert_eq!(cache.sound_file_problem(&path, no_decoder).is_some(), !(exists && !made), "case {case} told");
            if exists && !made {
                let calls = host.extract_calls;
                assert_eq!(cache.sound_file_wav(&mut host, &path), None, "case {case} retry");
                assert_eq!(host.extract_calls, calls + 1, "case {case} retry extracts");
                assert_eq!(cache.sound_file_problem(&path, no_decoder), None, "case {case} still told once");
            }
        }
    }

    #[test]
    fn playhead_and_lane_mapping() {
        use crate::test_util::Rng;
        let mut song = Song::make_default();
        song.bpm = 120.0;
        assert_eq!(playhead_seconds(&song, 479.6), song.seconds_for_ticks(480));
        assert_eq!(playhead_seconds(&song, 480.4), song.seconds_for_ticks(480));
        assert_eq!(playhead_seconds(&song, 480.5), song.seconds_for_ticks(481)); // llround: half away from zero
        assert_eq!(playhead_seconds(&song, -3.0), 0.0);
        assert_eq!(playhead_seconds(&song, 0.0), 0.0);
        let map = TempoMap::new(&song, 600.0);
        let x_to_tick = |x: i32| x as f64 * 96.0;
        let tick_to_x = |t: f64| t / 96.0;
        assert_eq!(seconds_at(&map, -50, x_to_tick), 0.0);
        assert_eq!(x_of(&map, 1.0, tick_to_x), 20);
        let mut rng = Rng::new(0x1a9e);
        let per_px = seconds_at(&map, 1, x_to_tick);
        for _ in 0..200 {
            let s = rng.f64_in(0.0, 120.0);
            let later = s + rng.f64_in(0.0, 10.0);
            let (x, x2) = (x_of(&map, s, tick_to_x), x_of(&map, later, tick_to_x));
            assert!(x2 >= x);
            let back = seconds_at(&map, x, x_to_tick);
            assert!(back <= s + 1e-9 && s - back <= per_px + 1e-9, "{s} -> {x} -> {back}");
        }
    }

    #[test]
    fn window_timer_hover_and_import_decisions() {
        use crate::test_util::Rng;
        use crate::video_player_view::Rect;
        let mut rng = Rng::new(0xd351);
        // show / sync over random window sets and track counts
        for _ in 0..200 {
            let mut open: Vec<i32> = (-2..8).filter(|_| rng.below(3) == 0).collect();
            let count = rng.below(7) as usize;
            let track = rng.below(10) as i32 - 2;
            let want = if open.contains(&track) {
                ShowWindow::Front
            } else if track < 0 || track as usize >= count {
                ShowWindow::Invalid
            } else {
                ShowWindow::Open
            };
            assert_eq!(show_window_decision(&open, track, count), want);
            let want_closed: Vec<i32> = open.iter().copied().filter(|t| *t >= count as i32).collect();
            assert_eq!(sync_windows(&mut open, count), want_closed);
            assert_eq!(open, open.iter().copied().filter(|t| *t < count as i32).collect::<Vec<_>>());
        }
        // timer: playhead strip only on x change; full repaint while pending and once after
        let mut timer = LanesTimer::new();
        let (mut last_x, mut was_pending) = (-1i32, false);
        for _ in 0..300 {
            let pt = if rng.below(4) == 0 { None } else { Some(rng.f64_in(0.0, 5000.0)) };
            let pending = rng.below(2) == 0;
            let got = timer.tick(pt, |t| t / 100.0, 200, pending);
            let x = pt.map_or(-1, |t| (t / 100.0) as i32);
            let want_rect = if x != last_x {
                Some(Rect::new(x.min(last_x) - 2, 0, (x - last_x).abs() + 5, 200))
            } else {
                None
            };
            assert_eq!(got.playhead_rect, want_rect);
            assert_eq!(got.repaint_all, pending || was_pending);
            last_x = x;
            was_pending = pending;
        }
        assert_eq!(lanes_timer_visibility(true), LanesTimerVisibility::StartAndTick);
        assert_eq!(lanes_timer_visibility(false), LanesTimerVisibility::Stop);
        // thumbnail wait: pending first, deadline strict; the 20 ms loop in miniature
        assert_eq!(thumb_wait_step(false, 1e9, 0.0), ThumbWait::Ready);
        assert_eq!(thumb_wait_step(true, 100.0, 100.0), ThumbWait::Sleep);
        assert_eq!(thumb_wait_step(true, 100.1, 100.0), ThumbWait::Timeout);
        for _ in 0..200 {
            let done: Vec<bool> = (0..rng.usize_below(6)).map(|_| rng.below(2) == 0).collect();
            assert_eq!(thumbs_pending(&done), done.iter().any(|d| !*d));
        }
        let mut done = [false, false];
        let mut outcome = ThumbWait::Sleep;
        for step in 0..100u32 {
            if step == 3 {
                done[0] = true; // one strip finishes at 60 ms
            }
            if step == 5 {
                done[1] = true;
            }
            outcome = thumb_wait_step(thumbs_pending(&done), step as f64 * 20.0, 1000.0);
            if outcome == ThumbWait::Ready {
                break;
            }
        }
        assert_eq!(outcome, ThumbWait::Ready);
        // hover: repaint only on a change; exit resets to no track/clip
        for _ in 0..100 {
            let hit = |v: u64| Hit { track: v as i32 - 1, clip: (v % 3) as i32 - 1, part: [Part::None, Part::Body, Part::Head][(v % 3) as usize] };
            let (a, b) = (hit(rng.below(9)), hit(rng.below(9)));
            assert_eq!(hover_next(a, b), (b, a != b));
            assert_eq!(hover_next(a, a), (a, false));
        }
        assert_eq!(exit_hover(), Hit { track: -1, clip: -1, part: Part::None });
        assert!(hover_next(Hit { track: 0, clip: 0, part: Part::Body }, exit_hover()).1);
        // import gate + choose position
        assert_eq!(import_video_decision(false, true, "/v/a.mp4", "nope"), ImportVideoDecision::MissingFile);
        assert_eq!(
            import_video_decision(true, false, "/v/a.mp4", "nope"),
            ImportVideoDecision::NoVideo { warning: "a.mp4\n\nnope".into() }
        );
        assert_eq!(import_video_decision(true, true, "/v/a.mp4", "nope"), ImportVideoDecision::Import);
        assert_eq!(choose_import_seconds(true, 12.5), 12.5);
        assert_eq!(choose_import_seconds(false, 12.5), 0.0);
    }

    #[test]
    fn import_plan_chooses_the_track_and_rate() {
        let t0 = track("a", 0, vec![clip(0.0, 10.0)]);
        let tracks = vec![t0, track("b", 0, vec![])];
        let settings = lynx_core::song::video::VideoSettings::default();
        let plan = import_video_plan(&tracks, &settings, 25.0, 5.0, 10.0, -1);
        assert_eq!((plan.track, plan.add_track), (1, false)); // the first track is busy in the span
        assert_eq!(plan.rate.unwrap().fps(), 25.0);
        assert_eq!(plan.start, 5.0);
        let plan = import_video_plan(&[], &settings, 29.97, -3.0, 0.0, -1);
        assert_eq!((plan.track, plan.add_track, plan.start, plan.duration), (0, true, 0.0, 10.0));
        assert!(plan.rate.is_some());
        // an explicit valid track is kept, even when busy
        assert_eq!(import_video_plan(&tracks, &settings, 25.0, 5.0, 10.0, 0).track, 0);
        // the start snaps to the frame grid
        let plan = import_video_plan(&[], &settings, 25.0, 1.01, 1.0, -1);
        assert!((plan.start - 1.0).abs() < 1e-9);
        // the user's rate is not replaced
        let mut user = settings.clone();
        user.rate_from_video = false;
        user.rate = lynx_core::videotime::rate_at(0);
        let plan = import_video_plan(&[], &user, 25.0, 0.0, 1.0, -1);
        assert_eq!(plan.rate, None);
        assert_eq!(plan.start, 0.0);
    }

    #[test]
    fn extract_audio_plan_ticks_offset_and_free_track() {
        use lynx_core::song::meter::PPQ;
        use lynx_core::song::Song;
        let mut song = Song::make_default();
        song.bpm = 120.0;
        let map = TempoMap::new(&song, 60.0);
        let c = clip(2.0, 3.0);
        let c = VideoClip { path: "/v/Take 1.mov".into(), offset: 0.5, ..c };
        // 120 bpm: 1 s = 2 * PPQ ticks
        let plan = extract_audio_plan(&c, &map, 120.0, PPQ as f64, &[], 1000);
        assert_eq!((plan.start, plan.length), (4 * PPQ, 6 * PPQ));
        assert_eq!(plan.offset, PPQ); // 0.5 s
        assert_eq!(plan.track, 0);
        assert!(plan.channel_name.starts_with("Take 1 (audio) "));
        assert_eq!(plan.wav_name, plan.channel_name.clone() + ".wav");
        // track 0 is busy in the span; a clip that only touches the end does not count
        assert_eq!(extract_audio_plan(&c, &map, 120.0, PPQ as f64, &[(0, 0, 10000)], 0).track, 1);
        assert_eq!(extract_audio_plan(&c, &map, 120.0, PPQ as f64, &[(0, 10 * PPQ, 20000)], 0).track, 0);
        // a zero-length span still gets a one-tick clip
        let tiny = VideoClip { start: 1.0, length: 0.0, ..VideoClip::default() };
        assert_eq!(extract_audio_plan(&tiny, &map, 120.0, PPQ as f64, &[], 0).length, 1);
    }

    #[test]
    fn mux_plan_places_the_picture_and_builds_the_arguments() {
        let rate = lynx_core::song::video::VideoSettings::default().rate; // 25 fps
        let c = VideoClip { offset: 1.0, ..clip(2.0, 5.0) };
        assert_eq!(mux_plan(None, true, 0.0, 10.0, &rate), Err(MuxError::NoClip));
        assert_eq!(mux_plan(Some(&c), true, 0.0, 0.0, &rate), Err(MuxError::UnreadableAudio));
        assert_eq!(mux_plan(Some(&c), false, 0.0, 10.0, &rate), Err(MuxError::UnreadableVideo));

        let p = mux_plan(Some(&c), true, 0.0, 10.0, &rate).unwrap();
        // black for 2 s, read from 1 s in, for min(clip length, audio left) seconds
        assert_eq!((p.delay, p.from, p.end), (2.0, 1.0, 5.0));
        assert_eq!(p.attempts, vec![MuxAttempt::Reencode("libx264"), MuxAttempt::Reencode("mpeg4")]);
        // the clip starts before the export: no lead-in, and the picture is read further in
        let p = mux_plan(Some(&c), true, 3.0, 10.0, &rate).unwrap();
        assert_eq!((p.delay, p.from), (0.0, 2.0));
        let p = mux_plan(Some(&c), true, 5.0, 10.0, &rate).unwrap();
        assert_eq!((p.delay, p.from), (0.0, 4.0));
        // the picture ends at the audio's end, or at the clip's
        let p = mux_plan(Some(&c), true, 0.0, 6.0, &rate).unwrap();
        assert_eq!((p.delay, p.from, p.end), (2.0, 1.0, 4.0));
        let p = mux_plan(Some(&c), true, 0.0, 1.0, &rate).unwrap();
        assert_eq!(p.end, -1.0); // the audio ends inside the lead-in (as the C++)
        // at the export's start with no offset: stream copy is tried first
        let at0 = VideoClip { start: 0.0, offset: 0.0, ..c.clone() };
        let p = mux_plan(Some(&at0), true, 0.0, 10.0, &rate).unwrap();
        assert_eq!(p.attempts[0], MuxAttempt::Copy);
        assert_eq!(p.attempts.len(), 3);
        assert_eq!(p.frame, 0.04); // one frame at the project's 25 fps
        // a lead-in or a file offset of half a frame or more: no copy
        let edge = VideoClip { start: 0.03, offset: 0.0, ..c.clone() };
        assert_eq!(mux_plan(Some(&edge), true, 0.0, 10.0, &rate).unwrap().attempts[0], MuxAttempt::Reencode("libx264"));
        let edge = VideoClip { start: 0.0, offset: 0.03, ..c.clone() };
        assert_eq!(mux_plan(Some(&edge), true, 0.0, 10.0, &rate).unwrap().attempts[0], MuxAttempt::Reencode("libx264"));
        let edge = VideoClip { start: 0.01, offset: 0.01, ..c.clone() };
        assert_eq!(mux_plan(Some(&edge), true, 0.0, 10.0, &rate).unwrap().attempts[0], MuxAttempt::Copy);

        assert_eq!(
            mux_copy_args("ffmpeg", "v.mp4", "a.wav", "o.mp4", 1.5),
            [
                "ffmpeg", "-hide_banner", "-nostdin", "-y", "-i", "v.mp4", "-i", "a.wav", "-map", "0:v:0", "-map", "1:a:0",
                "-c:v", "copy", "-c:a", "aac", "-b:a", "320k", "-t", "1.500000", "o.mp4",
            ]
        );
        assert_eq!(
            mux_reencode_args("ffmpeg", "v.mp4", "a.wav", "o.mp4", "libx264", &p, &rate),
            [
                "ffmpeg", "-hide_banner", "-nostdin", "-y", "-ss", "0.000000", "-t", "5.000000", "-i", "v.mp4", "-i", "a.wav",
                "-filter_complex",
                "[0:v:0]tpad=start_duration=0.000000:start_mode=add:color=black:stop_mode=add:stop_duration=5.000000,fps=25/1,format=yuv420p[v]",
                "-map", "[v]", "-map", "1:a:0", "-c:v", "libx264", "-crf", "16", "-preset", "medium", "-c:a", "aac", "-b:a",
                "320k", "-t", "10.000000", "o.mp4",
            ]
        );
        assert_eq!(
            mux_reencode_args("ffmpeg", "v.mp4", "a.wav", "o.mp4", "mpeg4", &p, &rate),
            [
                "ffmpeg", "-hide_banner", "-nostdin", "-y", "-ss", "0.000000", "-t", "5.000000", "-i", "v.mp4", "-i", "a.wav",
                "-filter_complex",
                "[0:v:0]tpad=start_duration=0.000000:start_mode=add:color=black:stop_mode=add:stop_duration=5.000000,fps=25/1,format=yuv420p[v]",
                "-map", "[v]", "-map", "1:a:0", "-c:v", "mpeg4", "-q:v", "2", "-c:a", "aac", "-b:a", "320k", "-t",
                "10.000000", "o.mp4",
            ]
        );
    }

    #[test]
    fn mux_attempts_run_in_order_until_one_wins() {
        let rate = Rate { num: 25, den: 1, drop: false };
        let at0 = VideoClip { start: 0.0, offset: 0.0, ..clip(0.0, 5.0) };
        let plan = mux_plan(Some(&at0), true, 0.0, 10.0, &rate).unwrap();
        assert_eq!(plan.attempts, vec![MuxAttempt::Copy, MuxAttempt::Reencode("libx264"), MuxAttempt::Reencode("mpeg4")]);

        // the copy wins at once: one attempt, no log reaches the user
        let mut seen = Vec::new();
        let out = run_mux_attempts(&plan, |a| {
            seen.push(*a);
            (0, true, "log".into())
        });
        assert_eq!(out, MuxOutcome::Written);
        assert_eq!(seen, vec![MuxAttempt::Copy]);

        // exit 0 without an output, and an output with a failing exit, both lose; the last log wins
        let mut seen = Vec::new();
        let out = run_mux_attempts(&plan, |a| {
            seen.push(*a);
            match a {
                MuxAttempt::Copy => (0, false, "copy log".into()),
                MuxAttempt::Reencode("libx264") => (1, true, "x264 log".into()),
                _ => (-1, false, "  mpeg4 log  \n".into()),
            }
        });
        assert_eq!(seen.len(), 3);
        assert_eq!(out, MuxOutcome::Failed("FFmpeg could not write the video:\nmpeg4 log".into()));

        // a later attempt can still win after failures
        let out = run_mux_attempts(&plan, |a| match a {
            MuxAttempt::Reencode("mpeg4") => (0, true, String::new()),
            _ => (2, false, "no".into()),
        });
        assert_eq!(out, MuxOutcome::Written);

        // no attempts: the failure message with an empty tail
        let mut empty = plan.clone();
        empty.attempts.clear();
        assert_eq!(
            run_mux_attempts(&empty, |_| (0, true, "unused".into())),
            MuxOutcome::Failed("FFmpeg could not write the video:\n".into())
        );

        // the tail: trimmed first, then the last 600 characters (not bytes)
        assert_eq!(mux_log_tail(""), "");
        assert_eq!(mux_log_tail("  \n\t "), "");
        assert_eq!(mux_log_tail("  abc  "), "abc");
        let long = format!("{}END  ", "x".repeat(700));
        let tail = mux_log_tail(&long);
        assert_eq!(tail.chars().count(), 600);
        assert!(tail.ends_with("END"));
        assert_eq!(tail, format!("{}END", "x".repeat(597)));
        let uni = "🎬".repeat(601);
        let tail = mux_log_tail(&uni);
        assert_eq!(tail.chars().count(), 600);
        assert!(tail.chars().all(|c| c == '🎬'));
    }

    #[test]
    fn lane_menu_clip_and_timecode_actions() {
        let mut song = Song::default();
        let mut c = clip(2.0, 5.0);
        c.uid = 7;
        c.offset = 1.0;
        song.video_tracks = vec![track("V1", 60, vec![c])];

        // split at the play position, snapped to the frame grid (3.01 s -> 3.0 s at 25 fps)
        let before = song.next_uid;
        assert!(split_clip_at_playhead(&mut song, 0, 0, 3.01));
        assert_eq!(song.next_uid, before + 1);
        let clips = &song.video_tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].start, clips[0].length, clips[0].uid), (2.0, 1.0, 7));
        assert_eq!((clips[1].start, clips[1].length, clips[1].offset), (3.0, 4.0, 2.0));
        assert_ne!(clips[1].uid, 7);
        // a split outside the clip, or at a stale index on a real track, fails (the uid is
        // still consumed, as the C++ argument is evaluated); a stale track consumes none
        let before = song.next_uid;
        assert!(!split_clip_at_playhead(&mut song, 0, 0, 2.0));
        assert!(!split_clip_at_playhead(&mut song, 0, 9, 3.5));
        assert_eq!(song.next_uid, before + 2);
        assert!(!split_clip_at_playhead(&mut song, 4, 0, 3.5));
        assert!(!split_clip_at_playhead(&mut song, -1, 0, 3.5));
        assert_eq!(song.next_uid, before + 2);
        assert_eq!(song.video_tracks[0].clips.len(), 2);

        // move the clip's start to the play position: moving clip 0 onto clip 1's span
        // clears under it (VideoTrack.cpp moveClip/clearUnder), splitting clip 1 into
        // 3..4 and 5..7 pieces, so the moved clip sorts to index 1 and is returned there
        assert_eq!(move_clip_start_to_playhead(&mut song, 0, 0, 4.02), 1);
        assert_eq!(song.video_tracks[0].clips.len(), 3);
        assert_eq!((song.video_tracks[0].clips[1].start, song.video_tracks[0].clips[1].uid), (4.0, 7));
        assert_eq!(move_clip_start_to_playhead(&mut song, 3, 0, 0.0), -1);
        assert_eq!(move_clip_start_to_playhead(&mut song, 0, 8, 0.0), -1);

        // the clip-start timecode box: initial text, accept, cancel, garbage, stale index
        assert_eq!(clip_start_timecode_text(&song.video, 4.0), "00:00:04:00");
        assert!(accept_clip_start_timecode(&mut song, 0, 1, "00:00:06:00", true));
        assert_eq!(song.video_tracks[0].clips[2].start, 6.0);
        assert!(!accept_clip_start_timecode(&mut song, 0, 2, "00:00:01:00", false));
        assert_eq!(song.video_tracks[0].clips[2].start, 6.0);
        assert!(!accept_clip_start_timecode(&mut song, 0, 2, "not a timecode", true));
        assert!(!accept_clip_start_timecode(&mut song, 0, 9, "00:00:01:00", true));
        assert!(!accept_clip_start_timecode(&mut song, 9, 0, "00:00:01:00", true));
        // a negative typed timecode clamps to the song's start (moveClip floors at 0)
        assert!(accept_clip_start_timecode(&mut song, 0, 2, "-00:00:01:00", true));
        assert_eq!(song.video_tracks[0].clips[0].start, 0.0);

        // delete / add track
        assert!(delete_video_clip(&mut song, 0, 1));
        assert_eq!(song.video_tracks[0].clips.len(), 2);
        assert!(!delete_video_clip(&mut song, 0, 2));
        assert!(!delete_video_clip(&mut song, -1, 0));
        add_video_track(&mut song);
        assert_eq!(song.video_tracks.len(), 2);
        assert!(song.video_tracks[1].clips.is_empty());

        // frame rate / start timecode / toggles on the settings
        let mut settings = VideoSettings::default();
        settings.rate_from_video = true;
        set_frame_rate(&mut settings, Rate { num: 30, den: 1, drop: false });
        assert_eq!((settings.rate.num, settings.rate_from_video), (30, false));
        assert_eq!(start_timecode_text(&settings), "00:00:00:00");
        assert!(accept_start_timecode(&mut settings, "00:00:02:15", true)); // 75 frames at 30 fps
        assert_eq!(settings.start_timecode, 2.5);
        assert_eq!(start_timecode_text(&settings), "00:00:02:15");
        assert!(!accept_start_timecode(&mut settings, "00:00:05:00", false));
        assert!(!accept_start_timecode(&mut settings, "-00:00:01:00", true));
        assert!(!accept_start_timecode(&mut settings, "junk", true));
        assert_eq!(settings.start_timecode, 2.5);
        toggle_timecode_ruler(&mut settings);
        toggle_burn_in(&mut settings);
        assert_eq!((settings.show_timecode_ruler, settings.burn_in), (false, true));
        toggle_timecode_ruler(&mut settings);
        toggle_burn_in(&mut settings);
        assert_eq!((settings.show_timecode_ruler, settings.burn_in), (true, false));
    }

    fn win_input<'a>(track: Option<&'a VideoTrack>, seconds: f64, rate: &'a Rate) -> WindowTickInput<'a> {
        fn identity(p: &str) -> String {
            p.to_string()
        }
        WindowTickInput {
            track,
            seconds,
            overlay: false,
            track_title: "Video 1",
            resolve_path: &identity,
            info_has_video: true,
            path_exists: true,
            cannot_read: "cannot read",
            current_title: "Video",
            playing: true,
            image_changed: false,
            frame_count: 3,
            burn_in: false,
            burn_in_seconds: seconds,
            rate,
        }
    }

    #[test]
    fn video_window_timer_close_source_and_publish() {
        let rate = Rate { num: 25, den: 1, drop: false };
        let track = track(
            "hero",
            60,
            vec![VideoClip { path: "/v/a.mp4".into(), start: 0.0, offset: 2.0, length: 10.0, ..Default::default() }],
        );
        let mut timer = VideoWindowTimer::new();
        // a gone track closes the window and stops the timer, changing nothing
        assert_eq!(timer.tick(&win_input(None, 100.0, &rate)), WindowTick::Close);
        assert_eq!(timer.seconds(), 0.0);
        // first showing tick: the source loads, frames reset, then the still--1 count publishes
        let WindowTick::Tick(e) = timer.tick(&win_input(Some(&track), 5.0, &rate)) else { panic!("tick") };
        assert!(e.source_changed && e.size_decoder);
        assert_eq!(e.source_path, "/v/a.mp4");
        assert_eq!(e.request, Some((7.0, true))); // clip offset 2 + 5 s in
        assert!(e.publish && !e.clear_image && e.message.is_empty());
        assert_eq!(e.title, "Video 1 - a.mp4");
        assert!(e.rename);
        assert_eq!((timer.frames(), timer.image_valid(), timer.shown_path()), (3, true, "/v/a.mp4"));
        // steady state: no source change, no publish, no rename under the window's own name
        let mut input = win_input(Some(&track), 5.0, &rate);
        input.current_title = "Video 1 - a.mp4";
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.source_changed && e.source_path.is_empty() && !e.publish && !e.rename);
        assert_eq!(e.request, Some((7.0, true)));
        // changed pixels publish at the same count; a moved count publishes alone
        let mut input = win_input(Some(&track), 5.0, &rate);
        input.image_changed = true;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.publish);
        let mut input = win_input(Some(&track), 9.0, &rate);
        input.frame_count = 4;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.publish && timer.frames() == 4);
        assert_eq!(e.request, Some((11.0, true)));
        // the overlay repaint needs an installed overlay and a move past 1e-6 s
        let mut input = win_input(Some(&track), 9.0000005, &rate);
        input.overlay = true;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.overlay_repaint);
        let mut input = win_input(Some(&track), 9.000002, &rate);
        input.overlay = true;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.overlay_repaint);
        // a Close tick does not advance the stored seconds (the return comes first)
        assert_eq!(timer.tick(&win_input(None, 100.0, &rate)), WindowTick::Close);
        let mut input = win_input(Some(&track), 9.0000025, &rate);
        input.overlay = true;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.overlay_repaint); // 5e-7 from the last real tick, not from 100
    }

    #[test]
    fn video_window_timer_messages_and_burn_in() {
        let rate = Rate { num: 25, den: 1, drop: false };
        let track = track(
            "hero",
            60,
            vec![VideoClip { path: "/v/a.mp4".into(), start: 0.0, offset: 0.0, length: 10.0, ..Default::default() }],
        );
        let mut timer = VideoWindowTimer::new();
        // showing but unreadable: the decoder source stays empty and the message shows once
        let mut input = win_input(Some(&track), 5.0, &rate);
        input.info_has_video = false;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.source_changed && e.source_path.is_empty() && e.request.is_none() && !e.publish);
        assert!(e.clear_image && e.message == "cannot read");
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.clear_image && e.message == "cannot read");
        // a missing file says so, with its path
        let mut input = win_input(Some(&track), 5.0, &rate);
        input.info_has_video = false;
        input.path_exists = false;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.clear_image && e.message == "The video was not found:\n/v/a.mp4");
        // past the clip: no showing, the source unloads, the title drops the file name
        let WindowTick::Tick(e) = timer.tick(&win_input(Some(&track), 20.0, &rate)) else { panic!("tick") };
        assert!(e.source_changed && e.source_path.is_empty() && e.request.is_none());
        assert_eq!(e.title, "Video 1");
        assert_eq!(e.message, "No video at this position");
        assert!(e.clear_image);
        // a muted track shows nothing (its message is the mute one)
        let mut muted = track.clone();
        muted.muted = true;
        let WindowTick::Tick(e) = timer.tick(&win_input(Some(&muted), 5.0, &rate)) else { panic!("tick") };
        assert_eq!(e.message, "This video track is muted");
        assert_eq!(e.title, "Video 1");
        // burn-in: formatted timecode while on (repaint on change), empty while off
        let mut timer = VideoWindowTimer::new();
        let mut input = win_input(Some(&track), 5.0, &rate);
        input.burn_in = true;
        input.burn_in_seconds = 61.5;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert_eq!(e.burn_in, "00:01:01:12");
        assert!(e.burn_in_repaint);
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.burn_in_repaint);
        input.burn_in = false;
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(e.burn_in.is_empty() && e.burn_in_repaint);
        let WindowTick::Tick(e) = timer.tick(&input) else { panic!("tick") };
        assert!(!e.burn_in_repaint);
    }

    #[test]
    fn video_window_menu_toggles_and_surface_mouse() {
        use crate::test_util::Rng;
        let mut state = VideoWindowState::new();
        assert_eq!((state.keep_aspect(), state.always_on_top(), state.full_screen()), (true, false, false));
        // the menu as data: order, labels, ticks, and the size entries' enablement
        let menu = state.menu(true, 1920);
        let got: Vec<(&str, MenuAction, bool, bool)> =
            menu.iter().map(|e| (e.label.as_str(), e.action.clone(), e.ticked, e.enabled)).collect();
        assert_eq!(
            got,
            [
                ("Burn-in timecode", MenuAction::ToggleBurnIn, true, true),
                ("Keep aspect ratio", MenuAction::ToggleKeepAspect, true, true),
                ("Always on top", MenuAction::ToggleAlwaysOnTop, false, true),
                ("Full screen", MenuAction::ToggleFullScreen, false, true),
                ("", MenuAction::Separator, false, true),
                ("Video size 50%", MenuAction::SetVideoSize(50), false, true),
                ("Video size 100%", MenuAction::SetVideoSize(100), false, true),
                ("Video size 200%", MenuAction::SetVideoSize(200), false, true),
            ]
        );
        assert!(state.menu(false, 0).iter().filter(|e| matches!(e.action, MenuAction::SetVideoSize(_))).all(|e| !e.enabled));
        assert!(!state.menu(false, 0)[0].ticked);

        // burn-in belongs to the song: applying it changes no window state
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleBurnIn, 1920, 1080, 1.0), WindowMenuEffect::ToggleBurnIn);
        assert_eq!((state.keep_aspect(), state.always_on_top(), state.full_screen()), (true, false, false));
        // the toggles flip and report their new state
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleKeepAspect, 1920, 1080, 1.0), WindowMenuEffect::KeepAspect(false));
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleKeepAspect, 1920, 1080, 1.0), WindowMenuEffect::KeepAspect(true));
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleAlwaysOnTop, 1920, 1080, 1.0), WindowMenuEffect::AlwaysOnTop(true));
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleFullScreen, 1920, 1080, 1.0), WindowMenuEffect::FullScreen(true));
        assert!(state.menu(false, 1920)[3].ticked);
        // a size entry leaves full screen and sizes the content; a second one is already out
        assert_eq!(
            state.apply_menu_action(&MenuAction::SetVideoSize(50), 1920, 1080, 1.0),
            WindowMenuEffect::Resize { content: (960, 540), exit_full_screen: true }
        );
        assert!(!state.full_screen());
        assert_eq!(
            state.apply_menu_action(&MenuAction::SetVideoSize(200), 1920, 1080, 2.0),
            WindowMenuEffect::Resize { content: (1920, 1080), exit_full_screen: false }
        );
        // a disabled size entry (no known width) does nothing, full screen included
        state.apply_menu_action(&MenuAction::ToggleFullScreen, 1920, 1080, 1.0);
        assert_eq!(state.apply_menu_action(&MenuAction::SetVideoSize(100), 0, 1080, 1.0), WindowMenuEffect::None);
        assert!(state.full_screen());
        // other menus' actions are not this window's business
        assert_eq!(state.apply_menu_action(&MenuAction::ToggleMute, 1920, 1080, 1.0), WindowMenuEffect::None);
        assert_eq!(state.apply_menu_action(&MenuAction::Separator, 1920, 1080, 1.0), WindowMenuEffect::None);

        // the surface: double-click toggles full screen only with an owner; popup press shows the menu
        assert_eq!(state.surface_double_click(false), None);
        assert!(state.full_screen());
        assert_eq!(state.surface_double_click(true), Some(false));
        assert_eq!(state.surface_double_click(true), Some(true));
        assert_eq!(
            [
                window_surface_show_menu(false, false),
                window_surface_show_menu(false, true),
                window_surface_show_menu(true, false),
                window_surface_show_menu(true, true),
            ],
            [false, false, false, true]
        );

        // property: random entries against the rules written out
        let mut rng = Rng::new(0xae11_1905);
        let mut state = VideoWindowState::new();
        let (mut keep, mut always, mut full) = (true, false, false);
        for _ in 0..300 {
            let action = match rng.below(6) {
                0 => MenuAction::ToggleBurnIn,
                1 => MenuAction::ToggleKeepAspect,
                2 => MenuAction::ToggleAlwaysOnTop,
                3 => MenuAction::ToggleFullScreen,
                4 => MenuAction::SetVideoSize([50, 100, 200][rng.usize_below(3)]),
                _ => MenuAction::ToggleMute,
            };
            let w = if rng.below(4) == 0 { 0 } else { 1920 };
            let effect = state.apply_menu_action(&action, w, 1080, 1.0);
            match action {
                MenuAction::ToggleBurnIn => assert_eq!(effect, WindowMenuEffect::ToggleBurnIn),
                MenuAction::ToggleKeepAspect => {
                    keep = !keep;
                    assert_eq!(effect, WindowMenuEffect::KeepAspect(keep));
                }
                MenuAction::ToggleAlwaysOnTop => {
                    always = !always;
                    assert_eq!(effect, WindowMenuEffect::AlwaysOnTop(always));
                }
                MenuAction::ToggleFullScreen => {
                    full = !full;
                    assert_eq!(effect, WindowMenuEffect::FullScreen(full));
                }
                MenuAction::SetVideoSize(pct) => {
                    if w > 0 {
                        assert_eq!(effect, WindowMenuEffect::Resize { content: window_size_menu(w, 1080, 1.0, pct), exit_full_screen: full });
                        full = false;
                    } else {
                        assert_eq!(effect, WindowMenuEffect::None);
                    }
                }
                _ => assert_eq!(effect, WindowMenuEffect::None),
            }
            assert_eq!((state.keep_aspect(), state.always_on_top(), state.full_screen()), (keep, always, full));
            let menu = state.menu(true, w);
            assert_eq!(menu[1].ticked, keep);
            assert_eq!(menu[2].ticked, always);
            assert_eq!(menu[3].ticked, full);
        }
    }

    #[test]
    fn lanes_drag_press_move_and_mouse_up() {
        use crate::test_util::Rng;
        let mut drag = LanesDrag::new();
        assert_eq!((drag.drag(), drag.track(), drag.clip()), (Drag::None, -1, -1));
        drag.press(&MouseAction::BeginDrag { drag: Drag::Move, track: 2, clip: 3, grab_offset: 0.25 });
        assert_eq!((drag.drag(), drag.track(), drag.clip(), drag.grab_offset()), (Drag::Move, 2, 3, 0.25));
        drag.drag_moved_clip(5);
        assert_eq!(drag.clip(), 5);
        drag.drag_moved_clip(-1); // a failed move keeps the clip
        assert_eq!(drag.clip(), 5);
        // a press with no drag clears the drag only: track and clip stay stale, as in the C++
        drag.press(&MouseAction::SeekAtX);
        assert_eq!((drag.drag(), drag.track(), drag.clip()), (Drag::None, 2, 5));
        drag.press(&MouseAction::BeginDividerDrag { start_height: 200 });
        assert_eq!((drag.drag(), drag.track(), drag.clip(), drag.start_height()), (Drag::Divider, 2, 5, 200));
        drag.press(&MouseAction::BeginDrag { drag: Drag::Head, track: 0, clip: 1, grab_offset: 0.0 });
        assert_eq!((drag.drag(), drag.track(), drag.clip()), (Drag::Head, 0, 1));
        // mouseUp clears the drag and both indices
        drag.mouse_up();
        assert_eq!((drag.drag(), drag.track(), drag.clip()), (Drag::None, -1, -1));
        // property: presses, move results and releases against the C++ rules written out
        let mut rng = Rng::new(0xd12a_1905);
        let mut drag = LanesDrag::new();
        let (mut want_drag, mut want_track, mut want_clip, mut want_height) = (Drag::None, -1, -1, 0);
        for _ in 0..300 {
            match rng.below(5) {
                0 => {
                    drag.mouse_up();
                    want_drag = Drag::None;
                    want_track = -1;
                    want_clip = -1;
                }
                1 => {
                    let new_index = rng.below(6) as i32 - 1;
                    drag.drag_moved_clip(new_index);
                    if new_index >= 0 {
                        want_clip = new_index;
                    }
                }
                _ => {
                    let action = match rng.below(4) {
                        0 => MouseAction::BeginDrag {
                            drag: [Drag::Move, Drag::Head, Drag::Tail][rng.usize_below(3)],
                            track: rng.below(4) as i32,
                            clip: rng.below(4) as i32,
                            grab_offset: 0.0,
                        },
                        1 => MouseAction::BeginDividerDrag { start_height: rng.below(300) as i32 },
                        2 => MouseAction::SeekAtX,
                        _ => MouseAction::ToggleMute(rng.below(4) as i32),
                    };
                    drag.press(&action);
                    want_drag = Drag::None;
                    match action {
                        MouseAction::BeginDividerDrag { start_height } => {
                            want_drag = Drag::Divider;
                            want_height = start_height;
                        }
                        MouseAction::BeginDrag { drag: d, track: t, clip: c, .. } => {
                            want_drag = d;
                            want_track = t;
                            want_clip = c;
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(
                (drag.drag(), drag.track(), drag.clip(), drag.start_height()),
                (want_drag, want_track, want_clip, want_height)
            );
        }
    }

    #[test]
    fn video_window_geometry_and_texts() {
        use crate::video_player_view::Rect;
        assert_eq!(decoder_fit_size(640, 640, 1920, 1080, 1.0), (640, 360));
        assert_eq!(decoder_fit_size(640, 640, 1920, 1080, 2.0), (1280, 720)); // the display's scale
        assert_eq!(decoder_fit_size(320, 180, 640, 360, 1.0), (320, 180)); // down
        assert_eq!(decoder_fit_size(640, 360, 320, 180, 1.0), (640, 360)); // up (the window fits the surface)
        assert_eq!(decoder_fit_size(640, 360, 0, 0, 1.0), (640, 360));
        assert_eq!(decoder_fit_size(100, 100, 1920, 1080, 1.0), (100, 56)); // rounded to the nearest pixel
        assert_eq!(decoder_fit_size(640, 640, 1920, 1080, 1.5), (960, 540)); // the display's scale after the fit
        assert_eq!(decoder_fit_size(100, 100, 1920, 1080, 2.0), (200, 112));
        assert_eq!(decoder_fit_size(320, 200, 0, 1080, 1.0), (320, 200)); // one unknown side: the surface
        assert_eq!(decoder_fit_size(320, 200, 1920, 0, 1.0), (320, 200));
        assert_eq!(decoder_fit_size(320, 200, 1920, 1080, 0.5), (320, 180)); // DPI never below 1

        assert_eq!(picture_area(640, 360, 1920, 1080, true), Rect::new(0, 0, 640, 360));
        assert_eq!(picture_area(640, 360, 100, 100, true), Rect::new(140, 0, 360, 360));
        assert_eq!(picture_area(100, 100, 1920, 1080, true), Rect::new(0, 22, 100, 56)); // centred, rounded
        assert_eq!(picture_area(640, 360, 1280, 720, true), Rect::new(0, 0, 640, 360));
        assert_eq!(picture_area(640, 360, 100, 100, false), Rect::new(0, 0, 640, 360));
        assert_eq!(picture_area(640, 360, 0, 0, true), Rect::new(0, 0, 640, 360));
        assert_eq!(picture_area(640, 360, 0, 1080, true), Rect::new(0, 0, 640, 360));

        // 6% of 360 = 21.6 px: the box is the text plus 16, 41 px up, 30 px tall
        assert_eq!(burn_in_box(640, 360, 100.0), Rect::new(262, 319, 116, 30));
        assert_eq!(burn_in_box(640, 100, 10.2), Rect::new((640 - 27) / 2, 100 - 26, 27, 19)); // floor is 14 px
        assert_eq!(burn_in_box(1000, 1000, 10.0), Rect::new(487, 909, 26, 67)); // ceiling is 48 px

        assert_eq!(window_title("Video 1", Some("/v/hero take.mp4")), "Video 1 - hero take.mp4");
        assert_eq!(window_title("Video 1", None), "Video 1");
        assert_eq!(window_message(false, true, true, "", ""), "This video track is muted");
        assert_eq!(window_message(false, false, true, "", ""), "No video at this position");
        assert_eq!(window_message(true, false, false, "/v/a.mp4", ""), "The video was not found:\n/v/a.mp4");
        assert_eq!(window_message(true, false, true, "/v/a.mp4", "unreadable"), "unreadable");
        assert_eq!(window_message(true, false, true, "/v/a.mp4", ""), "");
        assert_eq!(window_size_menu(1920, 1080, 1.0, 50), (960, 540));
        assert_eq!(window_size_menu(1920, 1080, 2.0, 100), (960, 540));
        assert_eq!(window_size_menu(1920, 1080, 1.0, 150), (2880, 1620));
        assert_eq!(window_size_menu(1920, 1080, 2.0, 50), (480, 270));
        assert_eq!(window_size_menu(1920, 1080, 1.0, 0), (0, 0));
        assert_eq!(window_size_menu(1920, 1080, 0.5, 100), (1920, 1080)); // DPI never below 1
    }

    #[test]
    fn ruler_labels_and_thumbnail_tiling() {
        // 25 fps, 10 px/s: 10 s is the first step at 90 px
        assert_eq!(timecode_label_step(10.0, 25.0), 10.0);
        assert_eq!(timecode_label_step(9.0, 25.0), 10.0); // exactly 90 px
        assert_eq!(timecode_label_step(8.9, 25.0), 15.0);
        assert_eq!(timecode_label_step(100.0, 25.0), 1.0);
        assert_eq!(timecode_label_step(1.0, 25.0), 120.0);
        assert_eq!(timecode_label_step(0.001, 25.0), 3600.0);
        assert_eq!(timecode_label_step(0.0, 25.0), 3600.0);
        // no rate: one frame at 25
        assert_eq!(timecode_label_step(2300.0, 0.0), 0.04);

        assert_eq!(thumbnail_tile_width(96, 54, 30), 53);
        assert_eq!(thumbnail_tile_width(96, 54, 28), 50);
        assert_eq!(thumbnail_tile_width(100, 50, 25), 50);
        assert_eq!(thumbnail_tile_width(96, 54, 2), 8); // the floor
        assert_eq!(thumbnail_tile_width(1, 54, 30), 8);
        assert_eq!(thumbnail_tile_width(0, 54, 30), 8);
        assert_eq!(thumbnail_tile_width(96, 0, 30), 8);
        assert_eq!(first_visible_thumbnail(100, 50, 53), 0);
        assert_eq!(first_visible_thumbnail(100, 152, 53), 0);
        assert_eq!(first_visible_thumbnail(100, 153, 53), 1);
        assert_eq!(first_visible_thumbnail(100, 200, 53), 1);
        assert_eq!(first_visible_thumbnail(100, 1000, 53), 16);
        assert_eq!(first_visible_thumbnail(100, -100, 53), 0);
        assert_eq!(first_visible_thumbnail(100, 200, 0), 0);

        assert_eq!(clip_count_text(0), "empty");
        assert_eq!(clip_count_text(1), "1 clips"); // as the C++ has it
        assert_eq!(clip_count_text(2), "2 clips");
        assert_eq!(clip_count_text(3), "3 clips");
    }

    #[test]
    fn thumbnail_plan_at_extreme_lengths() {
        // nothing drawable
        assert_eq!(thumb_plan(false, 10.0, 96, 54), None);
        assert_eq!(thumb_plan(true, 0.0, 96, 54), None);
        assert_eq!(thumb_plan(true, -1.0, 96, 54), None);
        assert_eq!(thumb_plan(true, f64::NAN, 96, 54), None);
        assert_eq!(thumb_plan(true, f64::INFINITY, 96, 54), None);
        assert_eq!(thumb_plan(true, 10.0, 0, 54), None);
        assert_eq!(thumb_plan(true, 10.0, 96, 0), None);
        // a tiny and an enormous video both stay ~300 frames or fewer
        let tiny = thumb_plan(true, 1e-9, 96, 54).unwrap();
        assert_eq!(tiny.count, 1);
        assert_eq!(tiny.interval, 0.5);
        let long = thumb_plan(true, f64::MAX, 96, 54).unwrap();
        assert!(long.count <= 301, "{}", long.count);
        assert_eq!(long.width, 96);
        assert_eq!(long.height, THUMB_HEIGHT);
        // the extreme index stays inside the video
        let plan = thumb_plan(true, 10.0, 96, 54).unwrap();
        let t = thumb_frame_time(&plan, usize::MAX, 30.0);
        assert!(t <= plan.duration && t >= 0.0, "{t}");
        assert_eq!(thumb_frame_time(&plan, 0, 0.0), 0.25); // no rate: 30 fps
        // a bad interval finds no thumbnail
        assert_eq!(thumb_at(0.0, &[true], 1.0), None);
        assert_eq!(thumb_at(-1.0, &[true], 1.0), None);
        assert_eq!(thumb_at(f64::NAN, &[true], 1.0), None);
        assert_eq!(thumb_at(f64::INFINITY, &[true], 1.0), None);
        assert_eq!(thumb_at(1.0, &[], 1.0), None);
        // no overflow between the extremes
        assert_eq!(first_visible_thumbnail(i32::MAX, i32::MIN, 1), 0);
        assert_eq!(first_visible_thumbnail(i32::MIN, i32::MAX, 1), i32::MAX);
        assert_eq!(thumbnail_tile_width(i32::MAX, 1, i32::MAX), i32::MAX);
        assert_eq!(thumbnail_tile_width(i32::MIN, 1, 30), 8);
        assert_eq!(thumbnail_tile_width(96, 54, -1), 8);
    }

    #[test]
    fn ffmpeg_args_keep_paths_verbatim() {
        // Each path is one argument: spaces, quotes, a dash and non-ASCII need no escaping.
        let video = "/media/My Movies/it's \"quoted\" - take/日本語 🎬.mp4";
        let audio = "/tmp/a b/c'd\"/ünïcode.wav";
        let out = "/tmp/out dir/o'ut \"x\".mp4";
        let plan = thumb_plan(true, 10.0, 96, 54).unwrap();
        let thumbs = thumb_ffmpeg_args("ffmpeg", video, &plan);
        assert_eq!(thumbs[thumbs.iter().position(|a| a == "-i").unwrap() + 1], video);
        let copy = mux_copy_args("ffmpeg", video, audio, out, 1.5);
        for p in [video, audio, out] {
            assert_eq!(copy.iter().filter(|a| a.as_str() == p).count(), 1, "{p}");
        }
        let rate = lynx_core::videotime::rate_at(2);
        let clip = VideoClip { start: 2.0, offset: 1.0, length: 4.0, path: video.into(), ..Default::default() };
        let mux = mux_plan(Some(&clip), true, 0.0, 10.0, &rate).unwrap();
        let re = mux_reencode_args("ffmpeg", video, audio, out, "libx264", &mux, &rate);
        for p in [video, audio, out] {
            assert_eq!(re.iter().filter(|a| a.as_str() == p).count(), 1, "{p}");
        }
        // the filter text itself carries no path
        let filter = &re[re.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(!filter.contains("My Movies"));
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

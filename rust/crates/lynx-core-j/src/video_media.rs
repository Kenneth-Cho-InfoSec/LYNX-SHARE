//! LYNX's video decoding models. Port of the non-JUCE logic of `src/ui/VideoMedia.{h,cpp}`.
//!
//! The decoders themselves (Media Foundation, AVFoundation, the ffmpeg program) are behind
//! [`MediaBackend`] / [`Reader`]; the caches, the frame-request state, the BGRA scaler, the
//! interleaved-int16 stitching and the WAV writer are here.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::video_player::{AudioTrack, Info};

/// One open file, decoded on one thread at a time (the system decoders implement it).
pub trait Reader {
    fn info(&self) -> Info;
    /// The next frame read is the one at or before `seconds` (or a key frame before it).
    fn seek(&mut self, seconds: f64) -> bool;
    /// The next frame: BGRA rows top-down, its own size (which may change), and its time in seconds.
    fn next(&mut self) -> Option<Frame>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub bgra: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub time: f64,
}

/// The system's media decoder boundary: Media Foundation on Windows, AVFoundation on macOS.
/// The host implements it (the OS calls); [`native_backend_name`] is its name when there is one.
pub trait SystemDecoder: Reader {
    fn backend_name(&self) -> &'static str;
    /// The file's sound track: interleaved stereo int16 at `rate`.
    fn decode_audio(&self, path: &str, rate: f64) -> Option<Arc<AudioTrack>>;
}

// The platform's decoder marker: the host's reader implements the system trait on that OS.
#[cfg(target_os = "windows")]
pub trait MediaFoundationDecoder: SystemDecoder {}
#[cfg(target_os = "macos")]
pub trait AVFoundationDecoder: SystemDecoder {}

/// "Media Foundation", "AVFoundation", or empty when this system has none.
pub fn native_backend_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Media Foundation"
    }
    #[cfg(target_os = "macos")]
    {
        "AVFoundation"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        ""
    }
}

/// What a file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    /// ffmpeg's report (empty when the system's decoder read the file).
    pub report: String,
    pub info: Info,
    /// The decoder that reads it: the native backend's name, "ffmpeg", or empty (none).
    pub backend: String,
}

/// The OS / ffmpeg calls of the decoder layer.
pub trait MediaBackend {
    fn file_exists(&self, path: &str) -> bool;
    fn open_native(&self, path: &str) -> Option<Box<dyn Reader>>;
    fn decode_native_audio(&self, path: &str, rate: f64) -> Option<Arc<AudioTrack>>;
    /// "Media Foundation", "AVFoundation", or empty when this system has none.
    fn native_backend_name(&self) -> String;
    fn probe_ffmpeg(&self, path: &str) -> Probe;
    fn has_ffmpeg(&self) -> bool;
}

/// The probes, cached per path.
#[derive(Default)]
pub struct ProbeCache {
    probes: BTreeMap<String, Probe>,
}

impl ProbeCache {
    pub fn probe(&mut self, path: &str, env: &dyn MediaBackend) -> Probe {
        if let Some(p) = self.probes.get(path) {
            return p.clone();
        }
        if !env.file_exists(path) {
            return Probe::default(); // (not cached: it may appear later)
        }
        let mut p = Probe::default();
        if let Some(reader) = env.open_native(path) {
            p.info = reader.info();
            p.backend = env.native_backend_name();
        }
        if !p.info.has_video {
            // the system could not read the picture: ffmpeg may (a sound-only reading of the system is kept otherwise)
            let f = env.probe_ffmpeg(path);
            if f.info.has_video || !p.info.has_audio {
                p = f;
            }
        }
        if !p.backend.is_empty() || env.has_ffmpeg() {
            self.probes.insert(path.to_string(), p.clone()); // (without any decoder not cached: ffmpeg may be located later)
        }
        p
    }

    pub fn clear(&mut self) {
        self.probes.clear();
    }
}

/// Whether any decoder can be used at all on this machine (the system's, or ffmpeg).
pub fn can_decode_video(env: &dyn MediaBackend) -> bool {
    !env.native_backend_name().is_empty() || env.has_ffmpeg()
}

/// The sound tracks, decoded once per path.
#[derive(Default, Clone)]
struct TrackEntry {
    track: Option<Arc<AudioTrack>>,
    pending: bool,
    done: bool,
}

/// What the host should do after asking for a track.
#[derive(Debug, PartialEq)]
pub enum TrackRequest {
    /// Already decoded (or known to have no sound).
    Ready(Option<Arc<AudioTrack>>),
    /// Decode it now (the `wait` case: an export must have the sound).
    DecodeNow,
    /// A background decode was just started; call [`TrackCache::finish`] when it ends.
    Scheduled,
    /// A background decode is already running for this path.
    AlreadyPending,
}

#[derive(Default)]
pub struct TrackCache {
    tracks: BTreeMap<String, TrackEntry>,
}

impl TrackCache {
    pub fn request(&mut self, path: &str, wait: bool) -> TrackRequest {
        let e = self.tracks.entry(path.to_string()).or_default();
        if e.done {
            return TrackRequest::Ready(e.track.clone());
        }
        if !wait {
            if e.pending {
                return TrackRequest::AlreadyPending;
            }
            e.pending = true;
            return TrackRequest::Scheduled;
        }
        TrackRequest::DecodeNow
    }

    pub fn finish(&mut self, path: &str, track: Option<Arc<AudioTrack>>) {
        let e = self.tracks.entry(path.to_string()).or_default();
        if !e.done {
            e.track = track;
            e.done = true;
        }
        e.pending = false;
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }
}

/// The decode / display state of a frame decoder thread (the thread and the ffmpeg process are
/// the host's).
#[derive(Default)]
pub struct FrameState {
    pub path: String,
    pub info: Info,
    pub width: i32,
    pub height: i32,
    pub want_time: f64,
    pub want_moving: bool,
    pub restart: bool,
    pub shown_time: f64,
    pub frames: u64,
}

/// A scaled frame ready for the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PublishedFrame {
    pub bgra: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub time: f64,
}

impl FrameState {
    pub fn set_source(&mut self, path: &str, info: Info) {
        if path == self.path {
            return;
        }
        self.path = path.to_string();
        self.info = info;
        self.restart = true;
    }

    pub fn set_size(&mut self, w: i32, h: i32) {
        let w = (w & !1).clamp(16, 3840);
        let h = (h & !1).clamp(16, 2160);
        if w == self.width && h == self.height {
            return;
        }
        self.width = w;
        self.height = h;
        self.restart = true;
    }

    pub fn request(&mut self, t: f64, moving: bool) {
        if (t - self.want_time).abs() < 1e-6 && moving == self.want_moving {
            return;
        }
        self.want_time = t;
        self.want_moving = moving;
    }

    /// Scales a decoded BGRA frame into the shown size (never larger than the source).
    pub fn publish(&mut self, bgra: &[u8], src_w: i32, src_h: i32, mut w: i32, mut h: i32, t: f64) -> Option<PublishedFrame> {
        if bgra.is_empty() || src_w <= 0 || src_h <= 0 {
            return None;
        }
        // never larger than the source (the window scales up when it draws)
        if w > src_w || h > src_h {
            w = src_w;
            h = src_h;
        }
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut dst = vec![0u8; w as usize * h as usize * 4];
        scale_bgra(bgra, src_w, src_h, src_w * 4, &mut dst, w, h, w * 4);
        self.shown_time = t;
        self.frames += 1;
        Some(PublishedFrame { bgra: dst, width: w, height: h, time: t })
    }
}

/// Scales BGRA rows (area average when shrinking, nearest when growing); `dst` is `w × h × 4`.
pub fn scale_bgra(src: &[u8], src_w: i32, src_h: i32, src_stride: i32, dst: &mut [u8], w: i32, h: i32, dst_stride: i32) {
    if src_w <= 0 || src_h <= 0 || w <= 0 || h <= 0 {
        return;
    }
    let s_stride = src_stride.max(0) as usize;
    let d_stride = dst_stride.max(0) as usize;
    if src_w == w && src_h == h {
        for y in 0..h as usize {
            let d = &mut dst[y * d_stride..y * d_stride + w as usize * 4];
            let s = &src[y * s_stride..y * s_stride + w as usize * 4];
            d.copy_from_slice(s);
            for x in 0..w as usize {
                d[x * 4 + 3] = 255;
            }
        }
        return;
    }
    // each target pixel averages the source pixels whose centres fall in it (at least the nearest one)
    let mut x0 = vec![0i32; w as usize + 1];
    for (x, v) in x0.iter_mut().enumerate() {
        *v = ((x as i64 * src_w as i64) / w as i64) as i32;
    }
    for y in 0..h {
        let ya = ((y as i64 * src_h as i64) / h as i64) as i32;
        let mut yb = (((y + 1) as i64 * src_h as i64) / h as i64) as i32;
        if yb <= ya {
            yb = ya + 1;
        }
        yb = yb.min(src_h);
        let d = &mut dst[y as usize * d_stride..];
        for x in 0..w {
            let xa = x0[x as usize];
            let mut xb = x0[x as usize + 1];
            if xb <= xa {
                xb = xa + 1;
            }
            xb = xb.min(src_w);
            // (a step of up to 2 source pixels per axis while shrinking a lot: quick, and still smooth enough)
            let step_x = ((xb - xa) / 2).max(1);
            let step_y = ((yb - ya) / 2).max(1);
            let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut sy = ya;
            while sy < yb {
                let row = &src[sy as usize * s_stride..];
                let mut sx = xa;
                while sx < xb {
                    let px = &row[sx as usize * 4..];
                    b += px[0] as u32;
                    g += px[1] as u32;
                    r += px[2] as u32;
                    n += 1;
                    sx += step_x;
                }
                sy += step_y;
            }
            let xi = x as usize * 4;
            d[xi] = (b / n) as u8;
            d[xi + 1] = (g / n) as u8;
            d[xi + 2] = (r / n) as u8;
            d[xi + 3] = 255;
        }
    }
}

/// Appends interleaved little-endian int16 samples, carrying a byte split between two reads.
pub fn push_s16le(out: &mut Vec<i16>, data: &[u8], carry: &mut Option<u8>) {
    let mut i = 0usize;
    if let Some(c) = carry.take() {
        if !data.is_empty() {
            out.push(i16::from_le_bytes([c, data[0]]));
            i = 1;
        }
    }
    while i + 1 < data.len() {
        out.push(i16::from_le_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        *carry = Some(data[i]);
    }
}

/// The sound tracks' rate (`trackRate`): every decoded track is resampled to it.
pub const TRACK_RATE: f64 = 48000.0;

/// Which decoder `decodeTrack` uses for a path: the system decoder first (unless the probe came
/// from ffmpeg), then ffmpeg. `native_track` says the system decoder produced a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackDecodeSource {
    /// The file does not exist.
    NoFile,
    /// The probe found no audio in the file.
    NoAudio,
    /// The system decoder's track.
    Native,
    /// The ffmpeg process (also the fallback when the system decoder yields no track).
    Ffmpeg,
}

/// The `decodeTrack` decision given the probe of the file.
pub fn track_decode_source(exists: bool, info_has_audio: bool, backend: &str, native_track: bool) -> TrackDecodeSource {
    if !exists {
        return TrackDecodeSource::NoFile;
    }
    if !info_has_audio {
        return TrackDecodeSource::NoAudio;
    }
    if backend != "ffmpeg" && native_track {
        return TrackDecodeSource::Native;
    }
    TrackDecodeSource::Ffmpeg
}

/// The sample count `decodeTrackWithFfmpeg` reserves for a duration: `duration * rate * 2 + 4096`
/// (0 when the duration is not positive, as the C++ reserve is skipped then).
pub fn decode_track_reserve(duration: f64) -> usize {
    if duration > 0.0 {
        (duration * TRACK_RATE * 2.0) as usize + 4096
    } else {
        0
    }
}

/// The ffmpeg arguments of `decodeTrackWithFfmpeg`: the sound track as stereo s16le at
/// [`TRACK_RATE`] on stdout.
pub fn ffmpeg_decode_track_args(ffmpeg: &str, file: &str) -> Vec<String> {
    [
        ffmpeg, "-nostdin", "-v", "quiet", "-i", file, "-vn", "-sn", "-ac", "2", "-ar", "48000", "-f", "s16le", "-",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// Assembles the track `decodeTrackWithFfmpeg` reads from ffmpeg's stdout chunks: s16le samples
/// stitched across chunk boundaries ([`push_s16le`]), a dangling half frame dropped, and no
/// track at all when nothing was decoded. `duration` only sizes the reserve.
pub fn track_from_s16le_chunks<'a>(chunks: impl IntoIterator<Item = &'a [u8]>, duration: f64) -> Option<AudioTrack> {
    let mut samples = Vec::with_capacity(decode_track_reserve(duration));
    let mut carry = None;
    for chunk in chunks {
        push_s16le(&mut samples, chunk, &mut carry);
    }
    if samples.len() % 2 != 0 {
        samples.pop();
    }
    if samples.is_empty() {
        return None;
    }
    Some(AudioTrack { rate: TRACK_RATE, samples })
}

/// A sound track as a 16-bit stereo PCM WAV (the native branch of `extractAudioToWav`).
pub fn wav_from_track(track: &AudioTrack) -> Vec<u8> {
    let channels = 2u16;
    let rate = track.rate.round().max(1.0) as u32;
    let data_len = (track.frames().max(0) as u32).saturating_mul(channels as u32 * 2);
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.saturating_mul(channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in track.samples.iter().take(track.frames().max(0) as usize * 2) {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// The ffmpeg arguments of `extractAudioToWav` (a mono sound track stays mono: ffmpeg's mono →
/// stereo mix puts it 3 dB down on each side).
pub fn ffmpeg_extract_args(ffmpeg: &str, video: &str, wav: &str, report: &str) -> Vec<String> {
    let mut args = vec![
        ffmpeg.to_string(),
        "-nostdin".into(),
        "-v".into(),
        "quiet".into(),
        "-y".into(),
        "-i".into(),
        video.to_string(),
        "-vn".into(),
        "-sn".into(),
    ];
    if !report.contains(" mono,") && !report.contains(", mono") {
        args.extend(["-ac".to_string(), "2".to_string()]);
    }
    args.extend(["-c:a".to_string(), "pcm_s16le".to_string(), wav.to_string()]);
    args
}

/// The ffmpeg arguments of `extractSoundFileToWav`: the first audio stream as 32-bit float WAV at the
/// file's own rate and channel count.
pub fn ffmpeg_sound_file_args(ffmpeg: &str, file: &str, wav: &str) -> Vec<String> {
    [
        ffmpeg, "-nostdin", "-v", "quiet", "-y", "-i", file, "-vn", "-sn", "-dn", "-map", "0:a:0", "-c:a",
        "pcm_f32le", "-f", "wav", wav,
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// The message `soundFileMessage` shows for an audio file that could not be read: the ffmpeg
/// install help when there is no decoder at all, else that its audio could not be decoded.
pub fn sound_file_message(file_name: &str, no_decoder: bool) -> String {
    let ext = file_name.rsplit('.').next().unwrap_or("").trim_start_matches('.').to_uppercase();
    if no_decoder {
        let mut s = format!(
            "LYNX SHARE reads {ext} files on Linux with ffmpeg, which is not installed. Install it (free), then load the file again:"
        );
        s.push_str("\n\n");
        s.push_str("Ubuntu, Debian, Mint:  sudo apt install ffmpeg\n");
        s.push_str("Fedora:  sudo dnf install ffmpeg-free  (every codec: ffmpeg from RPM Fusion)\n");
        s.push_str("Arch, Manjaro:  sudo pacman -S ffmpeg\n");
        s.push_str("openSUSE:  sudo zypper install ffmpeg");
        return s;
    }
    format!("{file_name} could not be read: the audio in this file could not be decoded")
}

/// Which path `extractAudioToWav` takes for a video's sound track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackExtraction {
    /// No sound track to write.
    Nothing,
    /// The native decoder's track, as a WAV.
    Native,
    /// The ffmpeg process.
    Ffmpeg,
    /// There is sound but no decoder for it.
    NoDecoder,
}

/// The `extractAudioToWav` decision: the native decoder first unless the probe came from ffmpeg,
/// then ffmpeg. `native_track` says the platform decoder gave a sound track.
pub fn track_extraction(info_has_audio: bool, backend: &str, native_track: bool, has_ffmpeg: bool) -> TrackExtraction {
    if !info_has_audio {
        return TrackExtraction::Nothing;
    }
    if backend != "ffmpeg" && native_track {
        return TrackExtraction::Native;
    }
    if has_ffmpeg {
        TrackExtraction::Ffmpeg
    } else {
        TrackExtraction::NoDecoder
    }
}

/// Which path `extractSoundFileToWav` takes for an audio file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundExtraction {
    /// The native decoder's samples (float WAV at their rate and channels).
    Native,
    /// The ffmpeg process (32-bit float WAV).
    Ffmpeg,
    /// Nothing could read it; `no_decoder` says there is no decoder at all (the install help).
    Failed { no_decoder: bool },
}

/// The `extractSoundFileToWav` decision: the native samples when they were decoded, else ffmpeg.
/// With no ffmpeg it failed, and it has no decoder when the platform has no native backend.
pub fn sound_file_extraction(native_decoded: bool, has_ffmpeg: bool, native_backend: &str) -> SoundExtraction {
    if native_decoded {
        SoundExtraction::Native
    } else if has_ffmpeg {
        SoundExtraction::Ffmpeg
    } else {
        SoundExtraction::Failed { no_decoder: native_backend.is_empty() }
    }
}

/// How to install ffmpeg on this system, several lines.
pub fn ffmpeg_install_help(for_export: bool) -> String {
    let mut s = if for_export {
        "To export with video, install ffmpeg (free), then export again:".to_string()
    } else {
        "To read this video, install ffmpeg (free), then load the video again:".to_string()
    };
    s.push('\n');
    match std::env::consts::OS {
        "windows" => s.push_str("Windows: open a terminal and type  winget install Gyan.FFmpeg\n"),
        "macos" => s.push_str("macOS: install Homebrew, then type in a terminal  brew install ffmpeg\n"),
        _ => {
            s.push_str("Ubuntu, Debian, Mint:  sudo apt install ffmpeg\n");
            s.push_str("Fedora:  sudo dnf install ffmpeg-free  (every codec: ffmpeg from RPM Fusion)\n");
            s.push_str("Arch, Manjaro:  sudo pacman -S ffmpeg\n");
            s.push_str("openSUSE:  sudo zypper install ffmpeg\n");
        }
    }
    s.push_str("Or download it from ffmpeg.org and choose \"Locate ffmpeg...\".");
    s
}

/// The message for a file that no decoder could read.
pub fn cannot_read_message(path: &str, native_backend: &str, has_ffmpeg: bool) -> String {
    if !has_ffmpeg {
        if !native_backend.is_empty() {
            let ext = path.rsplit('.').next().unwrap_or("").trim_start_matches('.');
            return format!("This system cannot read this video file ({ext}).\n{}", ffmpeg_install_help(false));
        }
        return ffmpeg_install_help(false);
    }
    "Neither this system nor ffmpeg could read a video in this file".to_string()
}

/// An ffmpeg (or other decoder) process: the host starts it, the decoder reads its output.
pub trait FrameProcess: Send {
    /// Reads up to `out.len()` bytes; `Ok(0)` is the end (or an error).
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize>;
    fn is_running(&self) -> bool;
    fn kill(&mut self);
}

/// The OS calls of the frame decoder: finding ffmpeg and starting it.
pub trait ProcessHost {
    fn find_ffmpeg(&self) -> Option<String>;
    fn start_process(&mut self, args: &[String]) -> Option<Box<dyn FrameProcess>>;
}

fn stop_process(process: &mut Option<Box<dyn FrameProcess>>) {
    if let Some(mut old) = process.take() {
        if old.is_running() {
            old.kill();
        }
    }
}

fn read_frame(process: &mut Option<Box<dyn FrameProcess>>, bytes: &mut [u8]) -> bool {
    let Some(p) = process.as_mut() else { return false };
    let mut got = 0;
    while got < bytes.len() {
        match p.read(&mut bytes[got..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => got += n,
        }
    }
    true
}

fn start_process(
    process: &mut Option<Box<dyn FrameProcess>>,
    host: &mut dyn ProcessHost,
    path: &str,
    t: f64,
    w: i32,
    h: i32,
    fps: f64,
    moving: bool,
) {
    stop_process(process);
    let Some(ffmpeg) = host.find_ffmpeg() else { return };
    let mut args: Vec<String> = vec![
        ffmpeg,
        "-nostdin".into(),
        "-v".into(),
        "quiet".into(),
        "-ss".into(),
        format!("{t:.3}"),
        "-i".into(),
        path.to_string(),
        "-an".into(),
        "-sn".into(),
    ];
    if !moving {
        args.extend(["-frames:v".to_string(), "1".to_string()]);
    }
    args.extend([
        "-vf".to_string(),
        format!("fps={fps:.6},scale={w}:{h}:flags=bilinear"),
        "-pix_fmt".to_string(),
        "bgra".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
        "-".to_string(),
    ]);
    *process = host.start_process(&args);
}

/// The real process host: `std::process` children with piped stdout (the host owns the thread
/// and the sleeping; [`run_ffmpeg_loop`] / [`run_native_loop`] are the loop).
pub struct SystemProcessHost {
    pub command: String,
}

impl SystemProcessHost {
    pub fn new(command: impl Into<String>) -> Self {
        Self { command: command.into() }
    }

    /// ffmpeg's report of a file, read from its stderr.
    pub fn probe(&self, path: &str) -> Probe {
        probe_with_command(&self.command, path)
    }

    pub fn can_run(&self) -> bool {
        command_exists(&self.command)
    }
}

impl ProcessHost for SystemProcessHost {
    fn find_ffmpeg(&self) -> Option<String> {
        self.can_run().then(|| self.command.clone())
    }

    fn start_process(&mut self, args: &[String]) -> Option<Box<dyn FrameProcess>> {
        let mut child = std::process::Command::new(args.first()?)
            .args(&args[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        Some(Box::new(SystemProcess { child: Arc::new(Mutex::new(child)), stdout: std::io::BufReader::new(stdout) }))
    }
}

fn command_exists(command: &str) -> bool {
    if command.contains('/') {
        return std::path::Path::new(command).is_file();
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(command).is_file()))
        .unwrap_or(false)
}

/// Runs `command ... -i path` and parses its stderr report (the ffmpeg probe).
pub fn probe_with_command(command: &str, path: &str) -> Probe {
    let Ok(mut child) = std::process::Command::new(command)
        .args(["-hide_banner", "-nostdin", "-i", path])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    else {
        return Probe::default();
    };
    let mut report = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        report = String::from_utf8_lossy(&bytes).into_owned();
    }
    let _ = child.wait();
    let info = crate::video_player::parse_ffmpeg_report(&report);
    let backend = if info.has_video || info.has_audio { "ffmpeg".to_string() } else { String::new() };
    Probe { report, info, backend }
}

struct SystemProcess {
    child: Arc<Mutex<std::process::Child>>,
    stdout: std::io::BufReader<std::process::ChildStdout>,
}

impl FrameProcess for SystemProcess {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.stdout.read(out)
    }
    fn is_running(&self) -> bool {
        self.child.lock().unwrap().try_wait().map(|s| s.is_none()).unwrap_or(false)
    }
    fn kill(&mut self) {
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for SystemProcess {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap();
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// One pass of the ffmpeg loop, with the host sleeping: `keep_going(steps)` decides,
/// `sleep(ms)` is the C++ thread's wait. Stops the process at the end and returns the step count.
pub fn run_ffmpeg_loop(
    decoder: &mut FrameDecoder,
    host: &mut dyn ProcessHost,
    mut keep_going: impl FnMut(u64) -> bool,
    mut sleep: impl FnMut(f64),
) -> u64 {
    let mut steps = 0;
    while keep_going(steps) {
        let wait = decoder.step_ffmpeg(host);
        sleep(wait);
        steps += 1;
    }
    decoder.stop();
    steps
}

/// The same for the system decoder's loop.
pub fn run_native_loop(
    decoder: &mut FrameDecoder,
    reader: &mut dyn Reader,
    mut keep_going: impl FnMut(u64) -> bool,
    mut sleep: impl FnMut(f64),
) -> u64 {
    let mut steps = 0;
    while keep_going(steps) {
        let wait = decoder.step_native(reader);
        sleep(wait);
        steps += 1;
    }
    steps
}

/// What the decoder thread leaves behind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DecoderStats {
    pub steps: u64,
    pub frames: u64,
    pub dropped: u64,
    pub shown_time: f64,
}

/// A running decoder loop on its own OS thread, with cancellation and a join.
pub struct DecoderThread {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<DecoderStats>>,
}

impl DecoderThread {
    pub fn spawn_ffmpeg(
        decoder: FrameDecoder,
        host: Box<dyn ProcessHost + Send>,
        sleep: impl FnMut(f64) + Send + 'static,
    ) -> Self {
        Self::spawn_ffmpeg_with_stop(decoder, host, Arc::new(AtomicBool::new(false)), sleep)
    }

    /// `stop` is the cancellation token: set it (here or from [`stop_flag`](Self::stop_flag)) and
    /// the loop ends after its current step. A process blocked inside `read` ends when it returns.
    pub fn spawn_ffmpeg_with_stop(
        mut decoder: FrameDecoder,
        host: Box<dyn ProcessHost + Send>,
        stop: Arc<AtomicBool>,
        mut sleep: impl FnMut(f64) + Send + 'static,
    ) -> Self {
        let stop_in = stop.clone();
        let handle = std::thread::spawn(move || {
            let mut host = host;
            let host_ref: &mut dyn ProcessHost = &mut *host;
            let steps =
                run_ffmpeg_loop(&mut decoder, host_ref, |_| !stop_in.load(Ordering::Relaxed), |ms| sleep(ms));
            DecoderStats {
                steps,
                frames: decoder.frame_count(),
                dropped: decoder.dropped_count(),
                shown_time: decoder.frame_time(),
            }
        });
        Self { stop, handle: Some(handle) }
    }

    pub fn spawn_native<R: Reader + Send + 'static>(
        mut decoder: FrameDecoder,
        mut reader: R,
        stop: Arc<AtomicBool>,
        mut sleep: impl FnMut(f64) + Send + 'static,
    ) -> Self {
        let stop_in = stop.clone();
        let handle = std::thread::spawn(move || {
            let steps = run_native_loop(&mut decoder, &mut reader, |_| !stop_in.load(Ordering::Relaxed), |ms| sleep(ms));
            DecoderStats {
                steps,
                frames: decoder.frame_count(),
                dropped: decoder.dropped_count(),
                shown_time: decoder.frame_time(),
            }
        });
        Self { stop, handle: Some(handle) }
    }

    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_running(&self) -> bool {
        self.handle.as_ref().map(|h| !h.is_finished()).unwrap_or(false)
    }

    /// Waits for the thread and returns its stats.
    pub fn join(&mut self) -> Option<DecoderStats> {
        self.handle.take().map(|h| h.join().unwrap_or_default())
    }
}

impl Drop for DecoderThread {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct NativeSession {
    path: String,
    next: Frame,
    held: Frame,
    held_time: f64,
    last_decoded: f64,
    have_held: bool,
    at_end: bool,
    frame_dur: f64,
}

impl NativeSession {
    fn new(path: &str, reader: &dyn Reader) -> Self {
        let fps = reader.info().fps;
        Self {
            path: path.to_string(),
            next: Frame::default(),
            held: Frame::default(),
            held_time: -1e9,
            last_decoded: -1e9,
            have_held: false,
            at_end: false,
            frame_dur: 1.0 / if fps > 1.0 && fps < 1000.0 { fps } else { 30.0 },
        }
    }
}

#[derive(Debug)]
struct FfmpegSession {
    stream_start: f64,
    next_time: f64,
    eof_time: f64,
    fps: f64,
    w: i32,
    h: i32,
    streaming: bool,
    current: String,
    bytes: Vec<u8>,
}

impl Default for FfmpegSession {
    fn default() -> Self {
        Self {
            stream_start: 0.0,
            next_time: 0.0,
            eof_time: -1.0,
            fps: 30.0,
            w: 0,
            h: 0,
            streaming: false,
            current: String::new(),
            bytes: Vec::new(),
        }
    }
}

/// The frame decoder: the state machine of `FrameDecoder` in `src/ui/VideoMedia.cpp`, driven by the
/// host one step at a time (the C++ thread's waits are returned in milliseconds).
pub struct FrameDecoder {
    pub state: FrameState,
    shown_time: f64,
    last_shown: f64,
    frames: u64,
    dropped: u64,
    process: Option<Box<dyn FrameProcess>>,
    native: Option<NativeSession>,
    ffmpeg: FfmpegSession,
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            state: FrameState::default(),
            shown_time: 0.0,
            last_shown: -1e9,
            frames: 0,
            dropped: 0,
            process: None,
            native: None,
            ffmpeg: FfmpegSession { eof_time: -1.0, fps: 30.0, ..Default::default() },
        }
    }

    pub fn set_source(&mut self, path: &str, info: Info) {
        self.state.set_source(path, info);
    }
    pub fn set_size(&mut self, w: i32, h: i32) {
        self.state.set_size(w, h);
    }
    pub fn request(&mut self, t: f64, moving: bool) {
        self.state.request(t, moving);
    }
    /// The latest frame's time (UI thread).
    pub fn frame_time(&self) -> f64 {
        self.shown_time
    }
    pub fn frame_count(&self) -> u64 {
        self.frames
    }
    pub fn dropped_count(&self) -> u64 {
        self.dropped
    }
    pub fn process_running(&self) -> bool {
        self.process.as_ref().map(|p| p.is_running()).unwrap_or(false)
    }

    pub fn stop(&mut self) {
        stop_process(&mut self.process);
        self.ffmpeg.streaming = false;
    }

    /// One step of the system decoder's loop; returns how long the host should wait (ms).
    pub fn step_native(&mut self, reader: &mut dyn Reader) -> f64 {
        if self.native.as_ref().map(|s| s.path != self.state.path).unwrap_or(true) {
            self.native = Some(NativeSession::new(&self.state.path, reader));
            self.last_shown = -1e9;
        }
        let mut s = self.native.take().unwrap();
        let wait = self.native_step_inner(&mut s, reader);
        self.native = Some(s);
        wait
    }

    fn native_step_inner(&mut self, s: &mut NativeSession, reader: &mut dyn Reader) -> f64 {
        let t = self.state.want_time.max(0.0);
        let moving = self.state.want_moving;
        let fresh = self.state.restart;
        self.state.restart = false;
        let (w, h) = (self.state.width, self.state.height);
        if w <= 0 || h <= 0 {
            return 50.0;
        }
        if fresh {
            self.last_shown = -1e9; // (a new size: draw the frame again)
        }
        // the held frame covers t: show it (once)
        if s.have_held && s.held_time <= t + 1e-4 && (t < s.held_time + s.frame_dur || s.at_end) {
            if (s.held_time - self.last_shown).abs() > 1e-6 {
                self.publish(&s.held, w, h, s.held_time);
                self.last_shown = s.held_time;
            }
            if !moving || s.at_end {
                return if moving { 20.0 } else { 100.0 };
            }
        }
        // a jump back, or far ahead: seek (scrubbing); else decode on from where we are
        if !s.have_held || t < s.held_time - 1e-4 || t > s.last_decoded + 2.0 {
            reader.seek(t);
            s.have_held = false;
            s.at_end = false;
            s.last_decoded = -1e9;
        }
        // decode up to the frame of t (one frame ahead at most)
        let mut t = t;
        let mut interrupted = false;
        while !s.at_end && (!s.have_held || s.held_time + s.frame_dur <= t + 1e-4) {
            let Some(frame) = reader.next() else {
                s.at_end = true;
                break;
            };
            s.last_decoded = frame.time;
            if s.have_held && moving && s.held_time > self.last_shown + 1e-6 {
                self.dropped += 1; // decoded but never shown (late)
            }
            s.next = std::mem::take(&mut s.held);
            s.held = frame;
            s.held_time = s.held.time;
            s.have_held = true;
            // the wanted time moved back / the source changed meanwhile: start over
            if self.state.restart || self.state.want_time < s.held_time - 1.0 {
                interrupted = true;
                break;
            }
            t = t.max(self.state.want_time);
        }
        if interrupted {
            return 0.0;
        }
        if s.have_held && (s.held_time <= t + 1e-4 || !moving) && (s.held_time - self.last_shown).abs() > 1e-6 {
            // (a still before the video's first frame shows the first frame)
            self.publish(&s.held, w, h, s.held_time);
            self.last_shown = s.held_time;
        }
        if !s.have_held {
            return 100.0; // unreadable here
        }
        if moving {
            // until the held frame is due (ahead), or until the next one is (shown)
            let due = if s.held_time > t { s.held_time } else { s.held_time + s.frame_dur };
            ((due - t) * 1000.0).ceil().clamp(1.0, 20.0)
        } else {
            100.0
        }
    }

    fn publish(&mut self, f: &Frame, w: i32, h: i32, t: f64) {
        if self.state.publish(&f.bgra, f.width, f.height, w, h, t).is_some() {
            self.shown_time = t;
            self.frames += 1;
        }
    }

    /// One step of the ffmpeg process loop; returns how long the host should wait (ms).
    pub fn step_ffmpeg(&mut self, host: &mut dyn ProcessHost) -> f64 {
        let mut f = std::mem::take(&mut self.ffmpeg);
        let wait = self.ffmpeg_step_inner(&mut f, host);
        self.ffmpeg = f;
        wait
    }

    fn ffmpeg_step_inner(&mut self, f: &mut FfmpegSession, host: &mut dyn ProcessHost) -> f64 {
        let t = self.state.want_time.max(0.0);
        let moving = self.state.want_moving;
        let fresh = self.state.restart;
        self.state.restart = false;
        let p = self.state.path.clone();
        if fresh {
            f.w = self.state.width.min(1920);
            f.h = self.state.height.min(1080);
            let fps = self.state.info.fps;
            f.fps = if fps > 1.0 && fps < 240.0 { fps } else { 30.0 };
        }
        if p != f.current && !f.current.is_empty() {
            // the source changed: the next one's loop starts fresh
            stop_process(&mut self.process);
            self.state.restart = true;
            return 0.0;
        }
        if p.is_empty() || f.w <= 0 || f.h <= 0 {
            stop_process(&mut self.process);
            f.streaming = false;
            return 100.0;
        }
        let frame_time = 1.0 / f.fps;
        if fresh {
            f.eof_time = -1.0;
            self.last_shown = -1e9;
        }
        let size = f.w as usize * f.h as usize * 4;
        f.bytes.resize(size, 0);
        if !moving {
            if (t - self.last_shown).abs() < frame_time * 0.5 {
                if f.streaming {
                    stop_process(&mut self.process);
                    f.streaming = false;
                }
                return 50.0;
            }
            let (w, h, fps) = (f.w, f.h, f.fps);
            start_process(&mut self.process, host, &p, t, w, h, fps, false);
            f.current = p;
            f.streaming = false;
            if read_frame(&mut self.process, &mut f.bytes) {
                let bytes = std::mem::take(&mut f.bytes);
                let frame = Frame { bgra: bytes, width: w, height: h, time: t };
                self.publish(&frame, w, h, t);
                f.bytes = frame.bgra;
            }
            self.last_shown = t; // (past the end: the last frame stays)
            stop_process(&mut self.process);
            return 0.0;
        }
        if !f.streaming && f.eof_time >= 0.0 && p == f.current && t >= f.eof_time - frame_time {
            return 50.0;
        }
        if !f.streaming || p != f.current || t < f.stream_start - 1e-3 || t > f.next_time + 1.0 {
            let (w, h, fps) = (f.w, f.h, f.fps);
            start_process(&mut self.process, host, &p, t, w, h, fps, true);
            f.current = p;
            f.stream_start = t;
            f.next_time = t;
            f.eof_time = -1.0;
            f.streaming = self.process.is_some();
            if !f.streaming {
                return 200.0;
            }
        }
        if f.next_time > t + 0.04 {
            return ((f.next_time - t - 0.04) * 1000.0).clamp(2.0, 30.0);
        }
        if !read_frame(&mut self.process, &mut f.bytes) {
            stop_process(&mut self.process);
            f.streaming = false;
            f.eof_time = f.next_time;
            return 0.0;
        }
        let ft = f.next_time;
        f.next_time += frame_time;
        if f.next_time <= t {
            self.dropped += 1;
            return 0.0; // late: on to the frame of now
        }
        let bytes = std::mem::take(&mut f.bytes);
        let frame = Frame { bgra: bytes, width: f.w, height: f.h, time: ft };
        self.publish(&frame, f.w, f.h, ft);
        f.bytes = frame.bgra;
        self.last_shown = ft;
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_player::AudioTrack;

    #[test]
    fn scale_copies_and_forces_opaque() {
        let src = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut dst = vec![0u8; 8];
        scale_bgra(&src, 2, 1, 8, &mut dst, 2, 1, 8);
        assert_eq!(dst, vec![1, 2, 3, 255, 5, 6, 7, 255]);
    }

    #[test]
    fn scale_shrinks_by_area_average() {
        // 4x2 source, one 2x1 target: each pixel averages a 2x2 block (step 1 while the block is 2)
        let src: Vec<u8> = (0..8).flat_map(|i| [i * 10, i * 10 + 1, i * 10 + 2, 0]).collect();
        let mut dst = vec![0u8; 8];
        scale_bgra(&src, 4, 2, 16, &mut dst, 2, 1, 8);
        // block x 0..2, y 0..2: source pixels (0,0),(1,0),(0,1),(1,1) = indexes 0,1,4,5
        let b = (0 + 10 + 40 + 50) / 4;
        let g = (1 + 11 + 41 + 51) / 4;
        let r = (2 + 12 + 42 + 52) / 4;
        assert_eq!(&dst[0..4], &[b as u8, g as u8, r as u8, 255]);
        assert_eq!(dst[7], 255);
    }

    #[test]
    fn int16_stitching_carries_a_split_sample() {
        let mut out = Vec::new();
        let mut carry = None;
        push_s16le(&mut out, &[0x01, 0x00, 0x02], &mut carry);
        assert_eq!(out, vec![1]);
        assert_eq!(carry, Some(0x02));
        push_s16le(&mut out, &[0x03, 0x04, 0x05], &mut carry);
        assert_eq!(out, vec![1, 0x0302, 0x0504]);
        assert_eq!(carry, None);
    }

    #[test]
    fn decode_track_decision_args_and_assembly() {
        // decodeTrack: no file, then no audio, the system decoder unless the probe is ffmpeg's,
        // and ffmpeg as the fallback when the system yields no track
        assert_eq!(track_decode_source(false, true, "", true), TrackDecodeSource::NoFile);
        assert_eq!(track_decode_source(false, false, "ffmpeg", false), TrackDecodeSource::NoFile);
        assert_eq!(track_decode_source(true, false, "", true), TrackDecodeSource::NoAudio);
        assert_eq!(track_decode_source(true, true, "Media Foundation", true), TrackDecodeSource::Native);
        assert_eq!(track_decode_source(true, true, "ffmpeg", true), TrackDecodeSource::Ffmpeg);
        assert_eq!(track_decode_source(true, true, "", false), TrackDecodeSource::Ffmpeg);
        assert_eq!(track_decode_source(true, true, "AVFoundation", false), TrackDecodeSource::Ffmpeg);

        // the reserve and the ffmpeg arguments of decodeTrackWithFfmpeg
        assert_eq!(TRACK_RATE, 48000.0);
        assert_eq!(decode_track_reserve(0.0), 0);
        assert_eq!(decode_track_reserve(-3.0), 0);
        assert_eq!(decode_track_reserve(1.5), (1.5 * 48000.0 * 2.0) as usize + 4096);
        assert_eq!(
            ffmpeg_decode_track_args("ffmpeg", "/v/a b.mp4"),
            vec!["ffmpeg", "-nostdin", "-v", "quiet", "-i", "/v/a b.mp4", "-vn", "-sn", "-ac", "2", "-ar", "48000", "-f", "s16le", "-"]
        );

        // assembly: a sample split between chunks is stitched, the rate is trackRate
        let chunks: [&[u8]; 3] = [&[0x01, 0x00, 0x02], &[0x00, 0x03, 0x00, 0x04, 0x00], &[0x05]];
        let track = track_from_s16le_chunks(chunks, 1.0).expect("a track");
        assert_eq!(track.rate, TRACK_RATE);
        assert_eq!(track.samples, vec![1, 2, 3, 4]); // the last byte is a dangling half sample
        assert!(track.samples.capacity() >= decode_track_reserve(1.0));
        // a whole number of bytes but half a stereo frame: the stray sample is dropped
        let track = track_from_s16le_chunks([&[1u8, 0, 2, 0, 3, 0][..]], 0.0).expect("a track");
        assert_eq!(track.samples, vec![1, 2]);
        // negative samples keep their sign through the stitching
        let track = track_from_s16le_chunks([&[0xffu8, 0xff, 0x00, 0x80][..]], 0.0).expect("a track");
        assert_eq!(track.samples, vec![-1, i16::MIN]);
        // nothing decoded (or only a dangling byte drops to nothing): no track
        assert_eq!(track_from_s16le_chunks([&[][..]], 0.0), None);
        assert_eq!(track_from_s16le_chunks([&[0x07u8][..]], 2.0), None);
        let empty: [&[u8]; 0] = [];
        assert_eq!(track_from_s16le_chunks(empty, 0.0), None);
    }

    #[test]
    fn wav_has_a_header_and_the_samples() {
        let track = AudioTrack { rate: 48000.0, samples: vec![1, -1, 2, -2] };
        let wav = wav_from_track(&track);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes([wav[44], wav[45]]), 1);
        // an odd sample count: the stray half pair is dropped, the data length is whole frames
        let odd = wav_from_track(&AudioTrack { rate: 44100.0, samples: vec![1, 2, 3] });
        assert_eq!(u32::from_le_bytes(odd[40..44].try_into().unwrap()), 4);
        assert_eq!(odd.len(), 44 + 4);
        assert_eq!(&odd[44..48], &[1, 0, 2, 0]);
        // extreme and non-finite rates saturate instead of overflowing
        let huge = wav_from_track(&AudioTrack { rate: f64::MAX, samples: vec![] });
        assert_eq!(u32::from_le_bytes(huge[24..28].try_into().unwrap()), u32::MAX);
        assert_eq!(u32::from_le_bytes(huge[28..32].try_into().unwrap()), u32::MAX);
        let nan = wav_from_track(&AudioTrack { rate: f64::NAN, samples: vec![] });
        assert_eq!(u32::from_le_bytes(nan[24..28].try_into().unwrap()), 1);
    }

    #[test]
    fn ffmpeg_args_keep_paths_verbatim() {
        let video = "/media/My Movies/it's \"quoted\" - take/日本語 🎬.mp4";
        let wav = "/tmp/a b/c'd\"/ünïcode.wav";
        let extract = ffmpeg_extract_args("ffmpeg", video, wav, "Audio: pcm, 48000 Hz, stereo");
        assert_eq!(extract[extract.iter().position(|a| a == "-i").unwrap() + 1], video);
        assert_eq!(extract.last().unwrap(), wav);
        let sound = ffmpeg_sound_file_args("ffmpeg", video, wav);
        assert_eq!(sound[sound.iter().position(|a| a == "-i").unwrap() + 1], video);
        assert_eq!(sound.last().unwrap(), wav);
        // one argument each: nothing is split or escaped
        assert_eq!(extract.iter().filter(|a| a.as_str() == video).count(), 1);
        assert_eq!(sound.iter().filter(|a| a.as_str() == wav).count(), 1);
    }

    struct FakeBackend {
        exists: bool,
        native: Option<Info>,
        native_audio: bool,
        ffmpeg: Probe,
    }

    impl MediaBackend for FakeBackend {
        fn file_exists(&self, _path: &str) -> bool {
            self.exists
        }
        fn open_native(&self, _path: &str) -> Option<Box<dyn Reader>> {
            self.native.map(|info| Box::new(FakeReader(info)) as Box<dyn Reader>)
        }
        fn decode_native_audio(&self, _path: &str, _rate: f64) -> Option<Arc<AudioTrack>> {
            self.native_audio.then(|| Arc::new(AudioTrack { rate: 48000.0, samples: vec![0, 0] }))
        }
        fn native_backend_name(&self) -> String {
            if self.native.is_some() { "System".to_string() } else { String::new() }
        }
        fn probe_ffmpeg(&self, _path: &str) -> Probe {
            self.ffmpeg.clone()
        }
        fn has_ffmpeg(&self) -> bool {
            !self.ffmpeg.backend.is_empty()
        }
    }
    struct FakeReader(Info);
    impl Reader for FakeReader {
        fn info(&self) -> Info {
            self.0
        }
        fn seek(&mut self, _seconds: f64) -> bool {
            true
        }
        fn next(&mut self) -> Option<Frame> {
            None
        }
    }

    #[test]
    fn probe_keeps_the_native_sound_reading_and_caches() {
        let sound_only = Info { has_audio: true, ..Default::default() };
        let with_video = Info { has_video: true, width: 640, height: 360, ..Default::default() };
        let mut cache = ProbeCache::default();
        let backend = FakeBackend {
            exists: true,
            native: Some(sound_only),
            native_audio: true,
            ffmpeg: Probe { info: with_video, backend: "ffmpeg".into(), ..Default::default() },
        };
        // the system read only the sound: ffmpeg's picture reading wins
        let p = cache.probe("a.mp4", &backend);
        assert_eq!(p.backend, "ffmpeg");
        assert!(p.info.has_video);
        // cached now
        let empty = FakeBackend { exists: true, native: None, native_audio: false, ffmpeg: Probe::default() };
        assert!(cache.probe("a.mp4", &empty).info.has_video);
        assert!(cache.probe("missing.mp4", &empty).backend.is_empty()); // not cached
        cache.clear();
        assert!(cache.probe("a.mp4", &empty).backend.is_empty());
        assert!(can_decode_video(&backend));
        assert!(!can_decode_video(&empty));
    }

    #[test]
    fn track_cache_decodes_once() {
        let mut cache = TrackCache::default();
        assert_eq!(cache.request("a.mp4", false), TrackRequest::Scheduled);
        assert_eq!(cache.request("a.mp4", false), TrackRequest::AlreadyPending);
        let track = Arc::new(AudioTrack { rate: 48000.0, samples: vec![1, 2] });
        cache.finish("a.mp4", Some(track.clone()));
        assert_eq!(cache.request("a.mp4", false), TrackRequest::Ready(Some(track)));
        assert_eq!(cache.request("b.mp4", true), TrackRequest::DecodeNow);
    }

    #[test]
    fn frame_requests_are_thresholded_and_sizes_clamped() {
        let mut st = FrameState::default();
        st.set_source("a.mp4", Info::default());
        assert!(st.restart);
        st.restart = false;
        st.set_source("a.mp4", Info::default());
        assert!(!st.restart);
        st.set_size(375, 0);
        assert_eq!((st.width, st.height), (374, 16));
        st.request(1.0, true);
        st.request(1.0 + 1e-7, true);
        assert_eq!(st.want_time, 1.0);
        st.request(1.1, true);
        assert_eq!(st.want_time, 1.1);
        // publish: 2x1 BGRA into 4x2 is limited to the source
        let src = vec![9u8, 8, 7, 6, 5, 4, 3, 2];
        let f = st.publish(&src, 2, 1, 4, 2, 0.5).unwrap();
        assert_eq!((f.width, f.height), (2, 1));
        assert_eq!(f.bgra, vec![9, 8, 7, 255, 5, 4, 3, 255]);
        assert_eq!(st.shown_time, 0.5);
        assert_eq!(st.frames, 1);
        assert!(st.publish(&[], 2, 1, 2, 1, 0.0).is_none());
    }

    #[test]
    fn messages_name_the_platform_help() {
        let h = ffmpeg_install_help(false);
        assert!(h.contains("ffmpeg.org"));
        assert!(cannot_read_message("x.mxf", "System", false).contains("mxf"));
        assert_eq!(cannot_read_message("x.mxf", "", true), "Neither this system nor ffmpeg could read a video in this file");
    }

    #[test]
    fn ffmpeg_args_keep_mono_mono() {
        let stereo = ffmpeg_extract_args("ffmpeg", "a.mp4", "a.wav", "Audio: aac, stereo");
        assert!(stereo.windows(2).any(|w| w == ["-ac", "2"]));
        let mono = ffmpeg_extract_args("ffmpeg", "a.mp4", "a.wav", "Audio: pcm, 48000 Hz, mono, s16");
        assert!(!mono.windows(2).any(|w| w == ["-ac", "2"]));
        assert_eq!(&mono[mono.len() - 3..], &["-c:a".to_string(), "pcm_s16le".to_string(), "a.wav".to_string()]);
    }

    #[test]
    fn sound_file_args_and_messages() {
        assert_eq!(
            ffmpeg_sound_file_args("ffmpeg", "x.m4a", "x.wav"),
            [
                "ffmpeg", "-nostdin", "-v", "quiet", "-y", "-i", "x.m4a", "-vn", "-sn", "-dn", "-map", "0:a:0", "-c:a",
                "pcm_f32le", "-f", "wav", "x.wav"
            ]
        );
        let m = sound_file_message("Take.m4a", true);
        assert!(m.starts_with("LYNX SHARE reads M4A files"));
        assert!(m.contains("sudo apt install ffmpeg"));
        assert!(m.ends_with("sudo zypper install ffmpeg"));
        assert_eq!(
            sound_file_message("Take.m4a", false),
            "Take.m4a could not be read: the audio in this file could not be decoded"
        );
    }

    #[test]
    fn extraction_decisions_follow_the_decoders() {
        assert_eq!(track_extraction(false, "ffmpeg", true, true), TrackExtraction::Nothing);
        // the native decoder first, unless the probe came from ffmpeg
        assert_eq!(track_extraction(true, "coreaudio", true, false), TrackExtraction::Native);
        assert_eq!(track_extraction(true, "ffmpeg", true, true), TrackExtraction::Ffmpeg);
        assert_eq!(track_extraction(true, "coreaudio", false, true), TrackExtraction::Ffmpeg);
        assert_eq!(track_extraction(true, "coreaudio", false, false), TrackExtraction::NoDecoder);

        assert_eq!(sound_file_extraction(true, false, ""), SoundExtraction::Native);
        assert_eq!(sound_file_extraction(false, true, ""), SoundExtraction::Ffmpeg);
        assert_eq!(
            sound_file_extraction(false, false, ""),
            SoundExtraction::Failed { no_decoder: true } // no native backend, no ffmpeg
        );
        assert_eq!(
            sound_file_extraction(false, false, "CoreAudio"),
            SoundExtraction::Failed { no_decoder: false }
        );
    }

    // --- the frame decoder state machine ---

    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ScriptReader {
        info: Info,
        frames: VecDeque<Frame>,
        seeks: Vec<f64>,
    }

    impl Reader for ScriptReader {
        fn info(&self) -> Info {
            self.info
        }
        fn seek(&mut self, seconds: f64) -> bool {
            self.seeks.push(seconds);
            true
        }
        fn next(&mut self) -> Option<Frame> {
            self.frames.pop_front()
        }
    }

    fn frame(i: usize) -> Frame {
        Frame { bgra: vec![i as u8; 16], width: 2, height: 2, time: i as f64 / 30.0 }
    }

    struct FakeProcess {
        data: Vec<u8>,
        at: usize,
        running: bool,
        kills: Arc<AtomicUsize>,
    }

    impl FrameProcess for FakeProcess {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.at >= self.data.len() {
                return Ok(0);
            }
            let n = out.len().min(self.data.len() - self.at);
            out[..n].copy_from_slice(&self.data[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
        fn is_running(&self) -> bool {
            self.running
        }
        fn kill(&mut self) {
            self.kills.fetch_add(1, Ordering::Relaxed);
            self.running = false;
        }
    }

    struct FakeHost {
        ffmpeg: Option<String>,
        queue: VecDeque<Vec<u8>>,
        started: Vec<Vec<String>>,
        kills: Arc<AtomicUsize>,
    }

    impl FakeHost {
        fn new(ffmpeg: Option<&str>, queue: Vec<Vec<u8>>) -> Self {
            Self { ffmpeg: ffmpeg.map(str::to_string), queue: queue.into(), started: Vec::new(), kills: Arc::new(AtomicUsize::new(0)) }
        }
    }

    impl ProcessHost for FakeHost {
        fn find_ffmpeg(&self) -> Option<String> {
            self.ffmpeg.clone()
        }
        fn start_process(&mut self, args: &[String]) -> Option<Box<dyn FrameProcess>> {
            self.started.push(args.to_vec());
            Some(Box::new(FakeProcess {
                data: self.queue.pop_front().unwrap_or_default(),
                at: 0,
                running: true,
                kills: self.kills.clone(),
            }))
        }
    }

    #[test]
    fn native_decodes_drops_and_seeks_back() {
        let mut reader = ScriptReader {
            info: Info { fps: 30.0, has_video: true, ..Default::default() },
            frames: (0..20).map(frame).collect(),
            seeks: Vec::new(),
        };
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", reader.info);
        dec.set_size(2, 2);
        dec.request(0.05, true);
        let wait = dec.step_native(&mut reader);
        // frames 0 and 1/30 decoded; the first was never shown (late), the second is shown
        assert_eq!(dec.dropped_count(), 1);
        assert_eq!(dec.frame_count(), 1);
        assert!((dec.frame_time() - 1.0 / 30.0).abs() < 1e-9);
        assert_eq!(reader.seeks, vec![0.05]);
        assert!(wait > 0.0 && wait <= 20.0);
        // the held frame covers the time: nothing new
        let _ = dec.step_native(&mut reader);
        assert_eq!(dec.frame_count(), 1);
        // a jump back seeks
        dec.request(0.0, true);
        let _ = dec.step_native(&mut reader);
        assert_eq!(reader.seeks.last(), Some(&0.0));
    }

    #[test]
    fn ffmpeg_still_runs_one_process_per_frame() {
        let mut host = FakeHost::new(Some("ffmpeg"), vec![vec![5u8; 16 * 16 * 4]]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 30.0, has_video: true, ..Default::default() });
        dec.set_size(16, 16);
        dec.request(1.0, false);
        let _ = dec.step_ffmpeg(&mut host);
        assert_eq!(host.started.len(), 1);
        assert!(host.started[0].windows(2).any(|w| w == ["-frames:v", "1"]));
        assert!(host.started[0].windows(2).any(|w| w == ["-ss", "1.000"]));
        assert_eq!(dec.frame_count(), 1);
        assert_eq!(dec.frame_time(), 1.0);
        assert_eq!(host.kills.load(Ordering::Relaxed), 1);
        assert!(!dec.process_running());
        // the same still again does not restart
        let _ = dec.step_ffmpeg(&mut host);
        assert_eq!(host.started.len(), 1);
    }

    #[test]
    fn ffmpeg_streams_drops_and_restarts_on_drift() {
        let mut host = FakeHost::new(Some("ffmpeg"), vec![vec![7u8; 16 * 16 * 4 * 20]]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 30.0, has_video: true, ..Default::default() });
        dec.set_size(16, 16);
        dec.request(0.0, true);
        let _ = dec.step_ffmpeg(&mut host);
        assert_eq!(host.started.len(), 1);
        assert_eq!(dec.frame_time(), 0.0);
        // move on: the late frames are dropped until the frame of now is shown
        dec.request(0.2, true);
        for _ in 0..6 {
            let _ = dec.step_ffmpeg(&mut host);
        }
        assert!((dec.frame_time() - 0.2).abs() < 1e-9);
        assert!(dec.dropped_count() >= 5);
        // backpressure: the next frame is far ahead, so nothing is read
        dec.request(0.1, true);
        assert_eq!(dec.step_ffmpeg(&mut host), 30.0);
        assert!((dec.frame_time() - 0.2).abs() < 1e-9);
        // a jump far ahead restarts the process (the old one is killed)
        host.queue.push_back(vec![8u8; 16 * 16 * 4 * 20]);
        dec.request(5.0, true);
        let _ = dec.step_ffmpeg(&mut host);
        assert_eq!(host.started.len(), 2);
        assert!(host.kills.load(Ordering::Relaxed) >= 1);
        assert_eq!(dec.frame_time(), 5.0);
    }

    #[test]
    fn ffmpeg_end_stops_the_stream() {
        let mut host = FakeHost::new(Some("ffmpeg"), vec![Vec::new()]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 30.0, has_video: true, ..Default::default() });
        dec.set_size(16, 16);
        dec.request(0.0, true);
        assert_eq!(dec.step_ffmpeg(&mut host), 0.0);
        assert!(!dec.process_running());
        assert_eq!(host.kills.load(Ordering::Relaxed), 1);
        // at the end: wait, no new process
        assert_eq!(dec.step_ffmpeg(&mut host), 50.0);
        assert_eq!(host.started.len(), 1);
    }

    #[test]
    fn process_args_scale_and_cap_the_size() {
        let mut host = FakeHost::new(Some("ffmpeg"), vec![vec![0u8; 64 * 64 * 4]]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 29.97, has_video: true, ..Default::default() });
        dec.set_size(4000, 3000);
        dec.request(2.5, true);
        let _ = dec.step_ffmpeg(&mut host);
        let args = &host.started[0];
        assert!(args.windows(2).any(|w| w[0] == "-vf" && w[1] == "fps=29.970000,scale=1920:1080:flags=bilinear"));
        assert!(args.windows(2).any(|w| w == ["-ss", "2.500"]));
    }

    #[test]
    fn the_loop_runs_until_the_host_stops_it() {
        let mut host = FakeHost::new(Some("ffmpeg"), vec![vec![3u8; 16 * 16 * 4 * 5]]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 30.0, has_video: true, ..Default::default() });
        dec.set_size(16, 16);
        dec.request(0.0, true);
        let mut sleeps = 0;
        let steps = run_ffmpeg_loop(&mut dec, &mut host, |s| s < 3, |_| sleeps += 1);
        assert_eq!(steps, 3);
        assert_eq!(sleeps, 3);
        assert!(!dec.process_running());
    }

    #[test]
    fn the_decoder_thread_runs_and_is_cancelled() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_in = stop.clone();
        let sleeps = Arc::new(AtomicUsize::new(0));
        let sleeps_in = sleeps.clone();
        let host = FakeHost::new(Some("ffmpeg"), vec![vec![1u8; 16 * 16 * 4 * 10]]);
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", Info { fps: 30.0, has_video: true, ..Default::default() });
        dec.set_size(16, 16);
        dec.request(0.0, true);
        let mut thread = DecoderThread::spawn_ffmpeg_with_stop(dec, Box::new(host), stop, move |_| {
            // the host's sleeping: stop after four steps
            if sleeps_in.fetch_add(1, Ordering::Relaxed) + 1 >= 4 {
                stop_in.store(true, Ordering::Relaxed);
            }
        });
        let stats = thread.join().unwrap();
        assert_eq!(stats.steps, 4);
        assert_eq!(sleeps.load(Ordering::Relaxed), 4);
        assert!(stats.frames >= 1);
        assert!(!thread.is_running());
    }

    #[test]
    fn a_cancelled_thread_does_nothing() {
        let stop = Arc::new(AtomicBool::new(true));
        let host = FakeHost::new(Some("ffmpeg"), Vec::new());
        let mut thread = DecoderThread::spawn_ffmpeg_with_stop(FrameDecoder::new(), Box::new(host), stop, |_| {});
        assert_eq!(thread.join().unwrap().steps, 0);
    }

    #[test]
    fn the_native_thread_runs() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_in = stop.clone();
        let mut sleeps = 0;
        let reader = ScriptReader {
            info: Info { fps: 30.0, has_video: true, ..Default::default() },
            frames: (0..20).map(frame).collect(),
            seeks: Vec::new(),
        };
        let mut dec = FrameDecoder::new();
        dec.set_source("v.mp4", reader.info);
        dec.set_size(16, 16);
        dec.request(0.0, true);
        let mut thread = DecoderThread::spawn_native(dec, reader, stop, move |_| {
            sleeps += 1;
            if sleeps >= 2 {
                stop_in.store(true, Ordering::Relaxed);
            }
        });
        let stats = thread.join().unwrap();
        assert_eq!(stats.steps, 2);
    }

    struct FakeSystemDecoder {
        info: Info,
    }

    impl Reader for FakeSystemDecoder {
        fn info(&self) -> Info {
            self.info
        }
        fn seek(&mut self, _seconds: f64) -> bool {
            true
        }
        fn next(&mut self) -> Option<Frame> {
            None
        }
    }

    impl SystemDecoder for FakeSystemDecoder {
        fn backend_name(&self) -> &'static str {
            "Fake"
        }
        fn decode_audio(&self, _path: &str, rate: f64) -> Option<Arc<AudioTrack>> {
            Some(Arc::new(AudioTrack { rate, samples: vec![1, 2] }))
        }
    }

    #[test]
    fn the_system_decoder_boundary_has_a_fake() {
        let d = FakeSystemDecoder { info: Info { has_audio: true, ..Default::default() } };
        assert_eq!(d.backend_name(), "Fake");
        assert_eq!(d.decode_audio("a.mp4", 48000.0).unwrap().samples, vec![1, 2]);
        if cfg!(target_os = "windows") {
            assert_eq!(native_backend_name(), "Media Foundation");
        } else if cfg!(target_os = "macos") {
            assert_eq!(native_backend_name(), "AVFoundation");
        } else {
            assert_eq!(native_backend_name(), "");
        }
    }

    #[cfg(unix)]
    #[test]
    fn real_process_host_spawns_reads_and_kills() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("lynx-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| -> String {
            let p = dir.join(name);
            std::fs::write(&p, body).unwrap();
            let mut perm = std::fs::metadata(&p).unwrap().permissions();
            perm.set_mode(0o755);
            std::fs::set_permissions(&p, perm).unwrap();
            p.to_string_lossy().into_owned()
        };
        // a fake child command: writes 1024 bytes of frames and ends
        let frames = script("frames.sh", "#!/bin/sh\nhead -c 1024 /dev/zero\n");
        let mut host = SystemProcessHost::new(frames);
        assert!(host.can_run());
        assert!(host.find_ffmpeg().is_some());
        let cmd = host.command.clone();
        let mut process = host.start_process(&[cmd]).unwrap();
        let mut buf = vec![0u8; 1024];
        let mut got = 0;
        while got < buf.len() {
            let n = process.read(&mut buf[got..]).unwrap();
            assert!(n > 0);
            got += n;
        }
        assert_eq!(process.read(&mut buf).unwrap(), 0);
        // the child may take a moment to be reaped after the pipe closes
        for _ in 0..100 {
            if !process.is_running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!process.is_running());

        // kill stops a child that is still running
        let slow = script("slow.sh", "#!/bin/sh\nexec sleep 30\n");
        let mut host = SystemProcessHost::new(slow);
        let cmd = host.command.clone();
        let mut process = host.start_process(&[cmd]).unwrap();
        assert!(process.is_running());
        process.kill();
        assert!(!process.is_running());

        // stderr parsing: the fake command prints ffmpeg's report
        let probe_cmd = script(
            "probe.sh",
            "#!/bin/sh\ncat >&2 <<'EOF'\nInput #0, mov, from 'x.mp4':\n  Duration: 00:00:02.00, bitrate: 10 kb/s\n  Stream #0:0: Video: h264, 320x240, 25 fps\nEOF\nexit 0\n",
        );
        let p = probe_with_command(&probe_cmd, "x.mp4");
        assert_eq!(p.backend, "ffmpeg");
        assert!(p.info.has_video && p.info.width == 320 && p.info.height == 240);
        assert!((p.info.duration - 2.0).abs() < 1e-9 && (p.info.fps - 25.0).abs() < 1e-9);
        assert_eq!(probe_with_command("definitely-not-a-command-xyz", "x").backend, "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

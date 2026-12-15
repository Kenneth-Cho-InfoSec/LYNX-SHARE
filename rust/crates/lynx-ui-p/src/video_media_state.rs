//! The video media cache and the frame decoder's state. Port of the non-drawing logic of
//! `src/ui/VideoMedia.cpp`: probing (with its cache), the sound-track cache and extraction, the
//! decoder / ffmpeg messages, and `FrameDecoder`'s source / size / request state and scheduling
//! decisions.
//!
//! The actual decoding is the host: [`DecoderHost`] is what the system decoder and ffmpeg do in
//! the C++ (and the WAV writer). The frame thread, processes and JUCE images stay in the host.

use std::collections::HashMap;
use std::sync::Arc;

use lynx_core_j::video_player::{AudioTrack, Info};

pub const TRACK_RATE: f64 = 48000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub report: String, // ffmpeg's report (empty when the system's decoder read the file)
    pub info: Info,
    pub backend: String, // the decoder that reads it, or empty (none)
}

// What the host can do for the media cache.
pub trait DecoderHost {
    fn file_exists(&self, path: &str) -> bool;
    // "Media Foundation", "AVFoundation", or empty when this system has none
    fn native_backend(&self) -> &str;
    // the system decoder's report of the file, when it can read it
    fn open_native_info(&self, path: &str) -> Option<Info>;
    // ffmpeg's report of the file (empty when ffmpeg is missing)
    fn probe_ffmpeg(&self, path: &str) -> Probe;
    fn has_ffmpeg(&self) -> bool;
    fn decode_native_audio(&self, path: &str, rate: f64) -> Option<AudioTrack>;
    fn decode_ffmpeg_audio(&self, path: &str) -> Option<AudioTrack>;
    // the system's decoding of a compressed sound file: interleaved float, its channels and rate
    fn decode_native_samples(&self, path: &str) -> Option<(Vec<f32>, usize, f64)>;
    // WAV writers (the host's checked writer)
    fn write_wav_i16(&self, wav: &str, track: &AudioTrack) -> bool;
    fn write_wav_f32(&self, wav: &str, samples: &[f32], channels: usize, rate: f64) -> bool;
    fn wav_size(&self, wav: &str) -> u64;
    // ffmpeg: the video's sound track to `wav` (`force_stereo` per the report), or a sound file as float
    fn ffmpeg_extract_video_audio(&self, video: &str, wav: &str, force_stereo: bool) -> bool;
    fn ffmpeg_extract_sound_file(&self, file: &str, wav: &str) -> bool;
}

#[derive(Clone, Debug, Default)]
struct TrackEntry {
    track: Option<Arc<AudioTrack>>,
    pending: bool,
    done: bool,
}

// The probes and the sound tracks, cached per path.
#[derive(Default)]
pub struct MediaCache {
    probes: HashMap<String, Probe>,
    tracks: HashMap<String, TrackEntry>,
}

// A background decode handed to the host: it decodes and then calls `finish_track`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackRequest {
    Ready,
    Pending,
}

impl MediaCache {
    pub fn clear(&mut self) {
        self.probes.clear();
        self.tracks.clear();
    }

    // Cached per path (not cached without any decoder: ffmpeg may be located later).
    pub fn probe(&mut self, host: &dyn DecoderHost, path: &str) -> Probe {
        if let Some(p) = self.probes.get(path) {
            return p.clone();
        }
        if !host.file_exists(path) {
            return Probe::default(); // (not cached: it may appear later)
        }
        let mut p = Probe::default();
        if let Some(info) = host.open_native_info(path) {
            p.info = info;
            p.backend = host.native_backend().to_string();
        }
        if !p.info.has_video {
            // the system could not read the picture: ffmpeg may (a sound-only reading is kept otherwise)
            let f = host.probe_ffmpeg(path);
            if f.info.has_video || !p.info.has_audio {
                p = f;
            }
        }
        if !p.backend.is_empty() || host.has_ffmpeg() {
            self.probes.insert(path.to_string(), p.clone());
        }
        p
    }

    pub fn can_decode(host: &dyn DecoderHost) -> bool {
        !host.native_backend().is_empty() || host.has_ffmpeg()
    }

    // The sound track of `path`: ready now, or a background decode the host must run (then
    // `finish_track`). `wait` decodes now (an export must have the sound).
    pub fn provide_track(&mut self, host: &dyn DecoderHost, path: &str, wait: bool) -> TrackRequest {
        let e = self.tracks.entry(path.to_string()).or_default();
        if e.done {
            return TrackRequest::Ready;
        }
        if !wait {
            if !e.pending {
                e.pending = true;
            }
            return TrackRequest::Pending;
        }
        let track = decode_track(host, path);
        let e = self.tracks.entry(path.to_string()).or_default();
        if !e.done {
            e.track = track.map(Arc::new);
            e.done = true;
        }
        TrackRequest::Ready
    }

    pub fn finish_track(&mut self, path: &str, track: Option<AudioTrack>) {
        let e = self.tracks.entry(path.to_string()).or_default();
        e.track = track.map(Arc::new);
        e.done = true;
        e.pending = false;
    }

    pub fn track(&self, path: &str) -> Option<Arc<AudioTrack>> {
        self.tracks.get(path).and_then(|e| e.track.clone())
    }

    // Writes the video's sound track to a 16-bit stereo WAV. False: no sound / no decoder.
    pub fn extract_audio_to_wav(&mut self, host: &dyn DecoderHost, video: &str, wav: &str) -> bool {
        if !host.file_exists(video) {
            return false;
        }
        let p = self.probe(host, video);
        if !p.info.has_audio {
            return false;
        }
        if p.backend != "ffmpeg" {
            if let Some(t) = host.decode_native_audio(video, TRACK_RATE) {
                return host.write_wav_i16(wav, &t) && host.wav_size(wav) > 44;
            }
        }
        if !host.has_ffmpeg() {
            return false;
        }
        // a mono sound track stays mono (ffmpeg's mono → stereo mix is 3 dB down on each side)
        let force_stereo = !p.report.contains(" mono,") && !p.report.contains(", mono");
        host.ffmpeg_extract_video_audio(video, wav, force_stereo) && host.wav_size(wav) > 44
    }
}

fn decode_track(host: &dyn DecoderHost, path: &str) -> Option<AudioTrack> {
    host.decode_ffmpeg_audio(path)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundFileResult {
    pub ok: bool,
    pub no_decoder: bool,
}

// A compressed sound file as a 32-bit float WAV at its own rate and channels.
pub fn extract_sound_file_to_wav(host: &dyn DecoderHost, file: &str, wav: &str) -> SoundFileResult {
    let mut r = SoundFileResult::default();
    if !host.file_exists(file) {
        return r;
    }
    if let Some((data, channels, rate)) = host.decode_native_samples(file) {
        if channels > 0 && rate > 0.0 && !data.is_empty() {
            r.ok = host.write_wav_f32(wav, &data, channels, rate) && host.wav_size(wav) > 44;
            return r;
        }
    }
    if !host.has_ffmpeg() {
        r.no_decoder = host.native_backend().is_empty(); // (Windows / macOS: the system could not read it)
        return r;
    }
    r.ok = host.ffmpeg_extract_sound_file(file, wav) && host.wav_size(wav) > 44;
    r
}

// How to install ffmpeg on this system, several lines.
pub fn ffmpeg_install_help(for_export: bool) -> String {
    let mut s = if for_export {
        "To export with video, install ffmpeg (free), then export again:".to_string()
    } else {
        "To read this video, install ffmpeg (free), then load the video again:".to_string()
    };
    s.push('\n');
    if cfg!(target_os = "windows") {
        s += "Windows: open a terminal and type  winget install Gyan.FFmpeg\n";
    } else if cfg!(target_os = "macos") {
        s += "macOS: install Homebrew, then type in a terminal  brew install ffmpeg\n";
    } else {
        s += "Ubuntu, Debian, Mint:  sudo apt install ffmpeg\n";
        s += "Fedora:  sudo dnf install ffmpeg-free  (every codec: ffmpeg from RPM Fusion)\n";
        s += "Arch, Manjaro:  sudo pacman -S ffmpeg\n";
        s += "openSUSE:  sudo zypper install ffmpeg\n";
    }
    s += "Or download it from ffmpeg.org and choose \"Locate ffmpeg...\".";
    s
}

// The message for a video no decoder could read.
pub fn cannot_read_message(host: &dyn DecoderHost, path: &str) -> String {
    let native = host.native_backend();
    if !host.has_ffmpeg() {
        if !native.is_empty() {
            let ext = path.rsplit('.').next().filter(|_| path.contains('.')).unwrap_or("");
            return format!("This system cannot read this video file ({ext}).\n{}", ffmpeg_install_help(false));
        }
        return ffmpeg_install_help(false);
    }
    "Neither this system nor ffmpeg could read a video in this file".to_string()
}

// The message when a compressed sound file can't be loaded.
pub fn sound_file_message(file: &str, no_decoder: bool) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let ext = name.rsplit('.').next().filter(|_| name.contains('.')).unwrap_or("").to_uppercase();
    if no_decoder {
        return format!(
            "LYNX SHARE reads {ext} files on Linux with ffmpeg, which is not installed. Install it (free), then load the file again:\n\n\
             Ubuntu, Debian, Mint:  sudo apt install ffmpeg\n\
             Fedora:  sudo dnf install ffmpeg-free  (every codec: ffmpeg from RPM Fusion)\n\
             Arch, Manjaro:  sudo pacman -S ffmpeg\n\
             openSUSE:  sudo zypper install ffmpeg"
        );
    }
    format!("{name} could not be read: the audio in this file could not be decoded")
}

// --- the frames ---------------------------------------------------------------------------------------

// The frame duration of a reported rate (30 for an unknown one).
pub fn frame_duration(fps: f64) -> f64 {
    1.0 / if fps > 1.0 && fps < 1000.0 { fps } else { 30.0 }
}

// A seek is needed: nothing held, a jump back, or far ahead.
pub fn should_seek(have_held: bool, held_time: f64, last_decoded: f64, t: f64) -> bool {
    !have_held || t < held_time - 1e-4 || t > last_decoded + 2.0
}

// Decode on while the wanted time is not covered (one frame ahead at most).
pub fn needs_decode(have_held: bool, held_time: f64, frame_dur: f64, t: f64, at_end: bool) -> bool {
    !at_end && (!have_held || held_time + frame_dur <= t + 1e-4)
}

// A held frame that was decoded but never shown (late while playing).
pub fn is_late(held_time: f64, last_shown: f64, moving: bool) -> bool {
    moving && held_time > last_shown + 1e-6
}

// The held frame covers t: show it (once).
pub fn held_covers(held_time: f64, frame_dur: f64, t: f64, at_end: bool) -> bool {
    held_time <= t + 1e-4 && (t < held_time + frame_dur || at_end)
}

// Whether the held frame should be published now.
pub fn publish_needed(held_time: f64, last_shown: f64, t: f64, moving: bool) -> bool {
    (held_time <= t + 1e-4 || !moving) && (held_time - last_shown).abs() > 1e-6
}

// How long the frame thread waits before looking again.
pub fn wait_ms(held_time: f64, t: f64, frame_dur: f64, moving: bool) -> i32 {
    if moving {
        let due = if held_time > t { held_time } else { held_time + frame_dur };
        ((due - t) * 1000.0).ceil().clamp(1.0, 20.0) as i32
    } else {
        100
    }
}

// FrameDecoder's source / size / request state (the mutex-protected fields).
#[derive(Clone, Debug, Default)]
pub struct FrameDecoderState {
    pub path: String,
    pub info: Info,
    pub width: i32,
    pub height: i32,
    pub want_time: f64,
    pub want_moving: bool,
    pub restart: bool,
}

impl FrameDecoderState {
    pub fn set_source(&mut self, path: &str, info: Info) {
        if path == self.path {
            return;
        }
        self.path = path.to_string();
        self.info = info;
        self.restart = true;
    }

    // The shown size in pixels (≤ 3840 × 2160, even).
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

    // What the thread reads at the top of its loop: the wanted time, whether it moves, and
    // whether the size/source changed.
    pub fn take_want(&mut self) -> (f64, bool, bool) {
        let fresh = self.restart;
        self.restart = false;
        (self.want_time.max(0.0), self.want_moving, fresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakeHost {
        files: Vec<String>,
        native: bool,
        ffmpeg: bool,
        probe: Probe,
        native_info: Option<Info>,
        native_audio: Option<AudioTrack>,
        native_samples: Option<(Vec<f32>, usize, f64)>,
        wav_write: bool,
        wav_size: u64,
        ffmpeg_sound: bool,
        force_stereo: Cell<Option<bool>>,
        written: RefCell<Option<(String, Vec<f32>, usize, f64)>>,
    }

    impl Default for FakeHost {
        fn default() -> Self {
            Self {
                files: vec!["/v/clip.mp4".into()],
                native: false,
                ffmpeg: true,
                probe: Probe { report: "stereo".into(), info: Info { has_video: true, has_audio: true, duration: 5.0, ..Default::default() }, backend: "ffmpeg".into() },
                native_info: None,
                native_audio: None,
                native_samples: None,
                wav_write: true,
                wav_size: 100,
                ffmpeg_sound: true,
                force_stereo: Cell::new(None),
                written: RefCell::new(None),
            }
        }
    }

    impl DecoderHost for FakeHost {
        fn file_exists(&self, path: &str) -> bool {
            self.files.iter().any(|f| f == path)
        }
        fn native_backend(&self) -> &str {
            if self.native { "Fake" } else { "" }
        }
        fn open_native_info(&self, _: &str) -> Option<Info> {
            self.native_info.clone()
        }
        fn probe_ffmpeg(&self, _: &str) -> Probe {
            self.probe.clone()
        }
        fn has_ffmpeg(&self) -> bool {
            self.ffmpeg
        }
        fn decode_native_audio(&self, _: &str, _: f64) -> Option<AudioTrack> {
            self.native_audio.clone()
        }
        fn decode_ffmpeg_audio(&self, _: &str) -> Option<AudioTrack> {
            self.native_audio.clone()
        }
        fn decode_native_samples(&self, _: &str) -> Option<(Vec<f32>, usize, f64)> {
            self.native_samples.clone()
        }
        fn write_wav_i16(&self, _: &str, _: &AudioTrack) -> bool {
            true
        }
        fn write_wav_f32(&self, wav: &str, samples: &[f32], channels: usize, rate: f64) -> bool {
            if !self.wav_write {
                return false;
            }
            *self.written.borrow_mut() = Some((wav.to_string(), samples.to_vec(), channels, rate));
            true
        }
        fn wav_size(&self, _: &str) -> u64 {
            self.wav_size
        }
        fn ffmpeg_extract_video_audio(&self, _: &str, _: &str, force_stereo: bool) -> bool {
            self.force_stereo.set(Some(force_stereo));
            true
        }
        fn ffmpeg_extract_sound_file(&self, _: &str, _: &str) -> bool {
            self.ffmpeg_sound
        }
    }

    #[test]
    fn probes_are_cached_only_with_a_decoder() {
        let mut host = FakeHost { ffmpeg: false, ..Default::default() };
        let mut cache = MediaCache::default();
        let p = cache.probe(&host, "/v/clip.mp4");
        assert!(p.info.has_video);
        // no decoder: not cached
        host.ffmpeg = true;
        let again = cache.probe(&host, "/v/clip.mp4");
        assert_eq!(again, p);
        assert!(MediaCache::can_decode(&host));
        // a missing file is never cached
        assert_eq!(cache.probe(&host, "/v/none.mp4"), Probe::default());
        cache.clear();
        assert_eq!(cache.probe(&host, "/v/clip.mp4").info.duration, 5.0);
    }

    #[test]
    fn sound_tracks_are_decoded_once() {
        let host = FakeHost { native_audio: Some(AudioTrack { rate: 48000.0, samples: vec![1, 2] }), ..Default::default() };
        let mut cache = MediaCache::default();
        assert_eq!(cache.provide_track(&host, "/v/clip.mp4", false), TrackRequest::Pending);
        assert_eq!(cache.provide_track(&host, "/v/clip.mp4", false), TrackRequest::Pending); // already pending
        assert!(cache.track("/v/clip.mp4").is_none());
        cache.finish_track("/v/clip.mp4", host.native_audio.clone());
        assert_eq!(cache.provide_track(&host, "/v/clip.mp4", false), TrackRequest::Ready);
        assert_eq!(cache.track("/v/clip.mp4").unwrap().samples, vec![1, 2]);
        // waiting decodes now
        assert_eq!(cache.provide_track(&host, "/v/other.mp4", true), TrackRequest::Ready);
        assert!(cache.track("/v/other.mp4").is_some());
    }

    #[test]
    fn extracting_the_sound_and_the_messages() {
        let track = AudioTrack { rate: 48000.0, samples: vec![0; 8] };
        let host = FakeHost { native: true, native_audio: Some(track), ..Default::default() };
        let mut cache = MediaCache::default();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/tmp/a.wav"));
        assert!(!cache.extract_audio_to_wav(&host, "/v/none.mp4", "/tmp/a.wav"));

        let no_ff = FakeHost { ffmpeg: false, native: false, ..Default::default() };
        assert!(cannot_read_message(&no_ff, "/v/a.mp4").contains("ffmpeg"));
        assert!(cannot_read_message(&host, "/v/a.mp4").contains("Neither"));
        assert!(ffmpeg_install_help(true).starts_with("To export with video"));
        assert!(sound_file_message("/m/a.m4a", true).contains("M4A"));
        assert!(sound_file_message("/m/a.m4a", false).contains("a.m4a"));

        // a sound file the system can read: written as float at its own rate
        struct Samples(FakeHost);
        impl DecoderHost for Samples {
            fn decode_native_samples(&self, _: &str) -> Option<(Vec<f32>, usize, f64)> {
                Some((vec![0.5, -0.5], 2, 44100.0))
            }
            fn file_exists(&self, p: &str) -> bool {
                self.0.file_exists(p)
            }
            fn native_backend(&self) -> &str {
                self.0.native_backend()
            }
            fn open_native_info(&self, p: &str) -> Option<Info> {
                self.0.open_native_info(p)
            }
            fn probe_ffmpeg(&self, p: &str) -> Probe {
                self.0.probe_ffmpeg(p)
            }
            fn has_ffmpeg(&self) -> bool {
                self.0.has_ffmpeg()
            }
            fn decode_native_audio(&self, p: &str, r: f64) -> Option<AudioTrack> {
                self.0.decode_native_audio(p, r)
            }
            fn decode_ffmpeg_audio(&self, p: &str) -> Option<AudioTrack> {
                self.0.decode_ffmpeg_audio(p)
            }
            fn write_wav_i16(&self, p: &str, t: &AudioTrack) -> bool {
                self.0.write_wav_i16(p, t)
            }
            fn write_wav_f32(&self, w: &str, s: &[f32], c: usize, r: f64) -> bool {
                self.0.write_wav_f32(w, s, c, r)
            }
            fn wav_size(&self, p: &str) -> u64 {
                self.0.wav_size(p)
            }
            fn ffmpeg_extract_video_audio(&self, v: &str, w: &str, f: bool) -> bool {
                self.0.ffmpeg_extract_video_audio(v, w, f)
            }
            fn ffmpeg_extract_sound_file(&self, f: &str, w: &str) -> bool {
                self.0.ffmpeg_extract_sound_file(f, w)
            }
        }
        let h = Samples(FakeHost::default());
        let r = extract_sound_file_to_wav(&h, "/v/clip.mp4", "/tmp/a.wav");
        assert!(r.ok && !r.no_decoder);
        assert_eq!(*h.0.written.borrow(), Some(("/tmp/a.wav".to_string(), vec![0.5, -0.5], 2, 44100.0)));
    }

    #[test]
    fn frame_decoder_state_and_decisions() {
        let mut s = FrameDecoderState::default();
        s.set_source("/v/a.mp4", Info { fps: 25.0, ..Default::default() });
        assert!(s.restart);
        s.set_source("/v/a.mp4", Info::default());
        assert!(s.restart); // same path: restart stays as it was
        let (_, _, fresh) = s.take_want();
        assert!(fresh && !s.restart);
        s.set_size(641, 361);
        assert_eq!((s.width, s.height), (640, 360));
        s.request(2.0, true);
        s.request(2.0, true);
        assert_eq!(s.take_want(), (2.0, true, true));
        s.request(-1.0, false);
        assert_eq!(s.take_want(), (0.0, false, false)); // clamped

        assert_eq!(frame_duration(25.0), 0.04);
        assert_eq!(frame_duration(0.0), 1.0 / 30.0);
        // only a real rate is used; the rest fall back to 30
        assert_eq!(frame_duration(24.0), 1.0 / 24.0);
        assert_eq!(frame_duration(1.0), 1.0 / 30.0);
        assert_eq!(frame_duration(1000.0), 1.0 / 30.0);
        assert_eq!(frame_duration(-25.0), 1.0 / 30.0);
        assert!(should_seek(false, 0.0, 0.0, 0.0));
        assert!(should_seek(true, 5.0, 5.0, 4.0)); // back
        assert!(should_seek(true, 5.0, 5.0, 8.0)); // far ahead
        assert!(!should_seek(true, 5.0, 5.0, 6.0));
        assert!(needs_decode(true, 5.0, 0.04, 5.05, false));
        assert!(!needs_decode(true, 5.0, 0.04, 5.01, false));
        assert!(!needs_decode(true, 5.0, 0.04, 5.05, true));
        assert!(is_late(5.0, 4.0, true) && !is_late(5.0, 5.0, true) && !is_late(5.0, 4.0, false));
        assert!(held_covers(5.0, 0.04, 5.01, false) && !held_covers(5.0, 0.04, 5.05, false));
        assert!(publish_needed(5.0, 4.0, 5.0, true) && !publish_needed(5.0, 5.0, 5.0, true));
        assert_eq!(wait_ms(5.0, 5.0, 0.04, true), 20);
        assert_eq!(wait_ms(5.0, 5.0, 0.04, false), 100);
        // clamped to 1..20 ms
        assert_eq!(wait_ms(5.0, 5.0399, 0.04, true), 1);
        assert_eq!(wait_ms(5.0, 4.0, 0.04, true), 20);
        // at the end any held frame covers the wanted time
        assert!(held_covers(5.0, 0.04, 6.0, true));
        // a still publishes a frame even ahead of the wanted time (only once)
        assert!(publish_needed(5.0, 4.0, 4.0, false));
        assert!(!publish_needed(5.0, 5.0, 4.0, false));
    }

    #[test]
    fn a_system_reading_keeps_its_sound_unless_ffmpeg_has_picture() {
        let mut host = FakeHost { native: true, ..Default::default() };
        let ff = Probe {
            report: String::new(),
            info: Info { has_audio: true, duration: 5.0, ..Default::default() },
            backend: "ffmpeg".into(),
        };
        host.probe = ff.clone();
        // the system has the sound (no picture): ffmpeg's sound-only reading does not replace it
        host.native_info = Some(Info { has_audio: true, duration: 9.0, ..Default::default() });
        assert_eq!(MediaCache::default().probe(&host, "/v/clip.mp4").info.duration, 9.0);
        // the system read nothing: ffmpeg's reading is used
        host.native_info = Some(Info { duration: 9.0, ..Default::default() });
        assert_eq!(MediaCache::default().probe(&host, "/v/clip.mp4").info.duration, 5.0);
        // the system has the picture: ffmpeg is not consulted
        host.native_info = Some(Info { has_video: true, duration: 9.0, ..Default::default() });
        let mut faster = ff;
        faster.info.duration = 1.0;
        host.probe = faster;
        assert_eq!(MediaCache::default().probe(&host, "/v/clip.mp4").info.duration, 9.0);
    }

    #[test]
    fn sound_file_extraction_falls_back_and_reports() {
        // a missing file: nothing, and no "needs ffmpeg" message
        let host = FakeHost::default();
        assert_eq!(extract_sound_file_to_wav(&host, "/v/none", "/w"), SoundFileResult { ok: false, no_decoder: false });

        // the system's samples are unusable: ffmpeg is tried instead (nothing written by the system)
        let mut host = FakeHost::default();
        for bad in [(vec![1.0], 0, 48000.0), (vec![1.0], 2, 0.0), (vec![], 2, 48000.0)] {
            host.native_samples = Some(bad);
            assert!(extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);
            assert!(host.written.borrow().is_none());
        }

        // the system's samples: written as float at their rate and channels
        host.native_samples = Some((vec![0.5, -0.5], 2, 44100.0));
        assert!(extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);
        assert_eq!(*host.written.borrow(), Some(("/w".to_string(), vec![0.5, -0.5], 2, 44100.0)));
        // a failed write, or a WAV with no samples, is not ok
        host.wav_write = false;
        assert!(!extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);
        host.wav_write = true;
        host.wav_size = 44;
        assert!(!extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);

        // no ffmpeg: "needs ffmpeg" only when the system has no decoder either
        let mut host = FakeHost { ffmpeg: false, native: true, ..Default::default() };
        assert!(!extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").no_decoder);
        host.native = false;
        assert!(extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").no_decoder);

        // ffmpeg's extraction fails, then succeeds with a real WAV
        let mut host = FakeHost { ffmpeg_sound: false, ..Default::default() };
        assert!(!extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);
        host.ffmpeg_sound = true;
        host.wav_size = 45;
        assert!(extract_sound_file_to_wav(&host, "/v/clip.mp4", "/w").ok);
    }

    #[test]
    fn frame_decoder_size_clamps_and_source_changes() {
        let mut s = FrameDecoderState::default();
        s.set_size(1, 5000);
        assert_eq!((s.width, s.height), (16, 2160));
        s.set_size(3839, 1);
        assert_eq!((s.width, s.height), (3838, 16));
        s.set_size(4001, 2161);
        assert_eq!((s.width, s.height), (3840, 2160));
        // the same even size again: no new restart
        let _ = s.take_want();
        s.set_size(4000, 2160);
        assert!(!s.restart);

        // a request within 1e-6 of the wanted time is ignored; exactly 1e-6 is not
        s.request(1.0, false);
        s.request(1.0 + 5e-7, false);
        assert_eq!(s.want_time, 1.0);
        s.request(1.0 + 1e-6, true);
        assert_eq!(s.want_time, 1.0 + 1e-6);
        assert!(s.want_moving);

        // a new source replaces the info; the same path keeps it
        s.set_source("/a.mp4", Info { fps: 25.0, ..Default::default() });
        s.set_source("/b.mp4", Info { fps: 30.0, ..Default::default() });
        assert_eq!(s.info.fps, 30.0);
        s.set_source("/b.mp4", Info { fps: 60.0, ..Default::default() });
        assert_eq!(s.info.fps, 30.0);
    }

    #[test]
    fn the_audio_extraction_paths() {
        let track = AudioTrack { rate: 48000.0, samples: vec![0; 8] };
        let mut host = FakeHost { native: true, native_audio: Some(track), ..Default::default() };
        host.probe.backend = "Fake".into();
        let mut cache = MediaCache::default();
        // a missing file, or one with no sound: nothing
        assert!(!cache.extract_audio_to_wav(&host, "/v/none", "/a.wav"));
        host.probe.info.has_audio = false;
        assert!(!cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        host.probe.info.has_audio = true;

        // the system's decoder: its track written (but a WAV with no samples is refused)
        cache.clear();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        host.wav_size = 44;
        assert!(!cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        host.wav_size = 100;

        // no system track: ffmpeg, with stereo forced for a stereo report
        host.native_audio = None;
        cache.clear();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        assert_eq!(host.force_stereo.get(), Some(true));
        // a mono report is not forced to stereo, in either wording
        host.probe.report = " mono,".into();
        cache.clear();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        assert_eq!(host.force_stereo.get(), Some(false));
        host.probe.report = "audio, mono".into();
        cache.clear();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        assert_eq!(host.force_stereo.get(), Some(false));

        // ffmpeg's backend skips the system's track even when there is one
        host.probe.report = "stereo".into();
        host.probe.backend = "ffmpeg".into();
        host.native_audio = Some(AudioTrack { rate: 48000.0, samples: vec![0; 8] });
        cache.clear();
        assert!(cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
        assert_eq!(host.force_stereo.get(), Some(true));

        // no ffmpeg at all
        host.ffmpeg = false;
        cache.clear();
        assert!(!cache.extract_audio_to_wav(&host, "/v/clip.mp4", "/a.wav"));
    }

    #[test]
    fn the_track_cache_keeps_a_missing_track_and_clear_empties_it() {
        let host = FakeHost { native_audio: Some(AudioTrack { rate: 48000.0, samples: vec![1, 2] }), ..Default::default() };
        let mut cache = MediaCache::default();
        assert_eq!(cache.provide_track(&host, "/v/a.mp4", false), TrackRequest::Pending);
        // the background decode found nothing: done, no track
        cache.finish_track("/v/a.mp4", None);
        assert_eq!(cache.provide_track(&host, "/v/a.mp4", false), TrackRequest::Ready);
        assert_eq!(cache.provide_track(&host, "/v/a.mp4", true), TrackRequest::Ready); // done: no decode
        assert!(cache.track("/v/a.mp4").is_none());
        // a waiting decode on another path
        assert_eq!(cache.provide_track(&host, "/v/b.mp4", true), TrackRequest::Ready);
        assert_eq!(cache.track("/v/b.mp4").unwrap().samples, vec![1, 2]);
        cache.clear();
        assert!(cache.track("/v/a.mp4").is_none() && cache.track("/v/b.mp4").is_none());
    }

    #[test]
    fn the_messages_name_the_file_or_the_decoder() {
        // no ffmpeg: the install help, or the file type with a system decoder
        let none = FakeHost { ffmpeg: false, native: false, ..Default::default() };
        assert_eq!(cannot_read_message(&none, "/v/a.mp4"), ffmpeg_install_help(false));
        let native = FakeHost { ffmpeg: false, native: true, ..Default::default() };
        let m = cannot_read_message(&native, "/v/a.MP4");
        assert!(m.starts_with("This system cannot read this video file (MP4).\n"));
        // ffmpeg there: neither could read it
        assert_eq!(cannot_read_message(&FakeHost::default(), "/v/a.mp4"), "Neither this system nor ffmpeg could read a video in this file");
        // the help's two forms
        assert!(ffmpeg_install_help(false).starts_with("To read this video"));
        assert!(ffmpeg_install_help(true).starts_with("To export with video"));
        assert!(ffmpeg_install_help(false).ends_with("\"Locate ffmpeg...\"."));
        // the sound file's messages
        assert_eq!(sound_file_message("/m/a.m4a", false), "a.m4a could not be read: the audio in this file could not be decoded");
        assert!(sound_file_message("/m/a.m4a", true).starts_with("LYNX SHARE reads M4A files"));
        assert!(sound_file_message("C:\\m\\a.wav", false).starts_with("a.wav"));
    }
}

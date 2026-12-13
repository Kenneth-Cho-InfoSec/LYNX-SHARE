//! The media decoding boundary of `src/ui/VideoMediaWindows.cpp`: one [`Decoder`] interface, the ffmpeg process
//! decoder on Linux / macOS, and Media Foundation on Windows.
//!
//! Everything platform independent (the display aperture, time 0, row addressing, the audio conversion) is in
//! [`crate::video_media`]; this file only chooses and wires the decoder.

/// What a media file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub duration: f64,
    pub has_video: bool,
    pub has_audio: bool,
    pub width: i32,
    pub height: i32,
    pub fps: f64,
}

/// One decoded picture (BGRA, top-down).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub bgra: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// Seconds on the timeline (time 0 = the first frame).
    pub time: f64,
}

/// Decoded audio: interleaved i16.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioTrack {
    pub rate: f64,
    pub samples: Vec<i16>,
}

/// A media file being decoded.
pub trait Decoder {
    fn info(&self) -> Info;
    fn seek(&mut self, seconds: f64) -> bool;
    fn next_frame(&mut self) -> Option<Frame>;
    fn decode_audio(&mut self, rate: f64) -> Option<AudioTrack>;
}

/// Float PCM to i16, clamped.
pub fn pcm_f32_to_i16(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|&v| (v.clamp(-1.0, 1.0) as f64 * 32767.0).round() as i16).collect()
}

/// The info from `ffprobe`'s `stream=codec_type,width,height,r_frame_rate:format=duration` output.
pub fn parse_ffprobe(output: &str) -> Info {
    let mut info = Info::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "codec_type" if value.trim() == "video" => info.has_video = true,
            "codec_type" if value.trim() == "audio" => info.has_audio = true,
            "width" => info.width = value.trim().parse().unwrap_or(0),
            "height" => info.height = value.trim().parse().unwrap_or(0),
            "r_frame_rate" => {
                let (num, den) = value.trim().split_once('/').unwrap_or((value, "1"));
                let (num, den): (f64, f64) = (num.parse().unwrap_or(0.0), den.parse().unwrap_or(1.0));
                if num > 0.0 && den > 0.0 {
                    info.fps = num / den;
                }
            }
            "duration" => info.duration = value.trim().parse().unwrap_or(0.0),
            _ => {}
        }
    }
    if info.has_video && info.fps <= 0.0 {
        info.fps = 30.0;
    }
    info
}

/// The `ffprobe` arguments for a file.
pub fn ffprobe_args(path: &str) -> Vec<String> {
    [
        "-v", "error", "-show_entries", "stream=codec_type,width,height,r_frame_rate:format=duration", "-of",
        "default=noprint_wrappers=1", path,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The `ffmpeg` arguments that decode raw BGRA frames from `seconds` (no audio).
pub fn ffmpeg_video_args(path: &str, seconds: f64) -> Vec<String> {
    [
        "-v",
        "error",
        "-ss",
        &format!("{:.6}", seconds.max(0.0)),
        "-i",
        path,
        "-an",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The `ffmpeg` arguments that decode float stereo audio at `rate`.
pub fn ffmpeg_audio_args(path: &str, rate: f64) -> Vec<String> {
    [
        "-v",
        "error",
        "-i",
        path,
        "-vn",
        "-f",
        "f32le",
        "-ac",
        "2",
        "-ar",
        &format!("{}", rate.round() as i64),
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

// --- Linux / macOS: ffmpeg ----------------------------------------------------------------------------------------

#[cfg(not(windows))]
mod ffmpeg {
    use super::*;
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    /// Decodes through the `ffmpeg` / `ffprobe` programs.
    pub struct FfmpegDecoder {
        path: String,
        info: Info,
        /// Where the running video process was started.
        start: f64,
        /// Frames read from it since then.
        frames_done: u64,
        child: Option<Child>,
    }

    impl FfmpegDecoder {
        pub fn open(path: &str) -> Option<Self> {
            let output = Command::new("ffprobe").args(ffprobe_args(path)).output().ok()?;
            if !output.status.success() {
                return None;
            }
            Some(Self {
                path: path.to_string(),
                info: parse_ffprobe(&String::from_utf8_lossy(&output.stdout)),
                start: 0.0,
                frames_done: 0,
                child: None,
            })
        }

        fn spawn_video(&mut self) -> bool {
            self.kill();
            let child = Command::new("ffmpeg")
                .args(ffmpeg_video_args(&self.path, self.start))
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            match child {
                Ok(child) => {
                    self.frames_done = 0;
                    self.child = Some(child);
                    true
                }
                Err(_) => false,
            }
        }

        fn kill(&mut self) {
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl Drop for FfmpegDecoder {
        fn drop(&mut self) {
            self.kill();
        }
    }

    impl Decoder for FfmpegDecoder {
        fn info(&self) -> Info {
            self.info.clone()
        }

        fn seek(&mut self, seconds: f64) -> bool {
            if !self.info.has_video {
                return false;
            }
            self.start = seconds.max(0.0);
            self.spawn_video()
        }

        fn next_frame(&mut self) -> Option<Frame> {
            if !self.info.has_video || self.info.width <= 0 || self.info.height <= 0 {
                return None;
            }
            if self.child.is_none() && !self.spawn_video() {
                return None;
            }
            let size = self.info.width as usize * self.info.height as usize * 4;
            let mut bgra = vec![0u8; size];
            let stdout = self.child.as_mut()?.stdout.as_mut()?;
            stdout.read_exact(&mut bgra).ok()?;
            crate::video_media::force_alpha(&mut bgra);
            let fps = if self.info.fps > 0.0 { self.info.fps } else { 30.0 };
            let time = self.start + self.frames_done as f64 / fps;
            self.frames_done += 1;
            Some(Frame { bgra, width: self.info.width, height: self.info.height, time })
        }

        fn decode_audio(&mut self, rate: f64) -> Option<AudioTrack> {
            if !self.info.has_audio {
                return None;
            }
            let output = Command::new("ffmpeg").args(ffmpeg_audio_args(&self.path, rate)).output().ok()?;
            if !output.status.success() || output.stdout.is_empty() {
                return None;
            }
            let floats: Vec<f32> = output
                .stdout
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            Some(AudioTrack { rate, samples: pcm_f32_to_i16(&floats) })
        }
    }
}

#[cfg(not(windows))]
pub use ffmpeg::FfmpegDecoder as NativeDecoder;

#[cfg(not(windows))]
pub fn open_native(path: &str) -> Option<Box<dyn Decoder>> {
    NativeDecoder::open(path).map(|d| Box::new(d) as Box<dyn Decoder>)
}

// --- Windows: Media Foundation (the IMFSourceReader boundary is in mf_source_reader) ----------------------------

#[cfg(windows)]
pub use crate::mf_source_reader::MfReader as NativeDecoder;

#[cfg(windows)]
pub fn open_native(path: &str) -> Option<Box<dyn Decoder>> {
    crate::mf_source_reader::open_com(path).map(|d| Box::new(d) as Box<dyn Decoder>)
}


#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: &str = "codec_type=video\nwidth=1920\nheight=1080\nr_frame_rate=30000/1001\ncodec_type=audio\nduration=12.5\n";

    #[test]
    fn ffprobe_output_becomes_info() {
        let info = parse_ffprobe(PROBE);
        assert!(info.has_video && info.has_audio);
        assert_eq!((info.width, info.height), (1920, 1080));
        assert!((info.fps - 29.97).abs() < 0.01);
        assert_eq!(info.duration, 12.5);
        // no frame rate: 30
        let info = parse_ffprobe("codec_type=video\nwidth=10\nheight=10\n");
        assert_eq!(info.fps, 30.0);
        // no picture: no rate invented
        assert_eq!(parse_ffprobe("codec_type=audio\n").fps, 0.0);
    }

    #[test]
    fn command_lines() {
        let args = ffmpeg_video_args("/x/a.mp4", -2.0);
        assert_eq!(args[3], "0.000000");
        assert_eq!(args[5], "/x/a.mp4");
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "bgra"]));
        let audio = ffmpeg_audio_args("/x/a.mp4", 44100.4);
        assert!(audio.windows(2).any(|w| w == ["-ar", "44100"]));
        assert!(ffprobe_args("/x/a.mp4").contains(&"/x/a.mp4".to_string()));
    }

    #[test]
    fn float_pcm_is_clamped() {
        assert_eq!(pcm_f32_to_i16(&[0.0, 0.5, -0.5, 2.0, -2.0]), vec![0, 16384, -16384, 32767, -32767]);
    }
}

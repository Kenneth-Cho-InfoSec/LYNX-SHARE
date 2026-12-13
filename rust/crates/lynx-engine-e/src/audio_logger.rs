//! Port of `src/engine/AudioLogger.{h,cpp}`: while it is on, everything the Master plays is written to a WAV file
//! in the background, so an idea played live is never lost.
//!
//! The audio thread only copies the Master's block into the lock-free ring (`AudioCapture`); [`AudioLogger::drain`]
//! empties it into the file (the C++ background thread's loop body; the caller owns the thread here). The
//! [`LogSink`] is where the samples go; [`WavFileWriter`] writes 24-bit stereo PCM WAV.

use std::fs::{File, create_dir_all};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lynx_engine::audio_capture::{AudioCapture, OFF};

/// Where the logger's samples go (the C++ `juce::AudioFormatWriter`).
pub trait LogSink {
    /// Writes interleaved frames; false when the file failed.
    fn write(&mut self, left: &[f32], right: &[f32]) -> bool;
    /// Flushes and closes (the header gets its final length).
    fn finish(&mut self);
}

/// 24-bit stereo PCM WAV, as the C++ `WavAudioFormat` writer.
pub struct WavFileWriter {
    file: Option<File>,
    data_bytes: u32,
}

impl WavFileWriter {
    pub fn create(path: &Path, sample_rate: f64) -> std::io::Result<Self> {
        let mut file = File::create(path)?;
        let rate = sample_rate.round() as u32;
        let byte_rate = rate * 2 * 3;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&0u32.to_le_bytes()); // patched on finish
        h.extend_from_slice(b"WAVE");
        h.extend_from_slice(b"fmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes()); // PCM
        h.extend_from_slice(&2u16.to_le_bytes()); // stereo
        h.extend_from_slice(&rate.to_le_bytes());
        h.extend_from_slice(&byte_rate.to_le_bytes());
        h.extend_from_slice(&6u16.to_le_bytes()); // block align: 2 channels * 3 bytes
        h.extend_from_slice(&24u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&0u32.to_le_bytes()); // patched on finish
        file.write_all(&h)?;
        Ok(Self { file: Some(file), data_bytes: 0 })
    }
}

impl LogSink for WavFileWriter {
    fn write(&mut self, left: &[f32], right: &[f32]) -> bool {
        let Some(file) = self.file.as_mut() else { return false };
        let n = left.len().min(right.len());
        let mut bytes = Vec::with_capacity(n * 6);
        for i in 0..n {
            for v in [left[i], right[i]] {
                // 24-bit: the float clamped to [-1, 1), its top 24 bits
                let x = (v.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                bytes.extend_from_slice(&x.to_le_bytes()[..3]);
            }
        }
        match file.write_all(&bytes) {
            Ok(()) => {
                self.data_bytes = self.data_bytes.saturating_add(bytes.len() as u32);
                true
            }
            Err(_) => false,
        }
    }

    fn finish(&mut self) {
        if let Some(mut file) = self.file.take() {
            let data = self.data_bytes;
            let _ = file.seek(SeekFrom::Start(4));
            let _ = file.write_all(&(36 + data).to_le_bytes());
            let _ = file.seek(SeekFrom::Start(40));
            let _ = file.write_all(&data.to_le_bytes());
            let _ = file.flush();
        }
    }
}

/// The logger: the Master tap and the WAV file being written.
pub struct AudioLogger<'a> {
    tap: &'a AudioCapture,
    file: PathBuf,
    sink: Option<Box<dyn LogSink>>,
    rate: f64,
    frames_written: i64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl<'a> AudioLogger<'a> {
    pub fn new(tap: &'a AudioCapture) -> Self {
        Self { tap, file: PathBuf::new(), sink: None, rate: 0.0, frames_written: 0, left: Vec::new(), right: Vec::new() }
    }

    /// Documents/LYNX/Audio logger.
    pub fn default_folder() -> PathBuf {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        home.join("Documents").join("LYNX").join("Audio logger")
    }

    /// Starts a new file in `folder` ("LYNX log <date> <time>.wav", 24-bit stereo at `sample_rate`). False if the
    /// file cannot be created.
    pub fn start(&mut self, folder: &Path, sample_rate: f64) -> bool {
        self.stop();
        if sample_rate <= 0.0 || create_dir_all(folder).is_err() {
            return false;
        }
        let name = format!("LYNX log {}.wav", timestamp());
        let mut target = folder.join(&name);
        let mut n = 1;
        while target.exists() {
            target = folder.join(format!("LYNX log {} ({}).wav", timestamp(), n));
            n += 1;
        }
        match WavFileWriter::create(&target, sample_rate) {
            Ok(w) => {
                self.sink = Some(Box::new(w));
                self.file = target;
                self.rate = sample_rate;
                self.frames_written = 0;
            }
            Err(_) => return false,
        }
        self.tap.set_source(0); // the Master
        true
    }

    pub fn stop(&mut self) {
        if self.sink.is_none() {
            return;
        }
        self.tap.set_source(OFF);
        self.drain();
        if let Some(mut sink) = self.sink.take() {
            sink.finish(); // flushes and closes the file
        }
        self.rate = 0.0;
    }

    pub fn is_logging(&self) -> bool {
        self.sink.is_some()
    }
    pub fn current_file(&self) -> &Path {
        &self.file
    }
    pub fn seconds_written(&self) -> f64 {
        if self.rate > 0.0 { self.frames_written as f64 / self.rate } else { 0.0 }
    }

    /// The C++ drainer: pulls what the ring holds and writes it.
    pub fn drain(&mut self) {
        let Some(sink) = self.sink.as_mut() else { return };
        self.left.clear();
        self.right.clear();
        if self.tap.pull(&mut self.left, &mut self.right) <= 0 {
            return;
        }
        if sink.write(&self.left, &self.right) {
            self.frames_written += self.left.len() as i64;
        }
    }

    /// One pass of the background thread's loop (`run` in the C++: drain, then wait 100 ms).
    pub fn tick(&mut self) {
        self.drain();
    }
}

impl Drop for AudioLogger<'_> {
    fn drop(&mut self) {
        self.stop();
    }
}

fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}", of_day / 3600, of_day % 3600 / 60, of_day % 60)
}

// Howard Hinnant's days-to-civil date, for the file name (the C++ uses juce::Time::formatted).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn unique_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lynx-engine-e-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn audio_logger_writes_a_wav_of_the_master() {
        let dir = unique_dir("logger");
        let tap = AudioCapture::new();
        let mut logger = AudioLogger::new(&tap);
        assert!(logger.start(&dir, 48000.0));
        assert!(logger.is_logging());
        assert_eq!(tap.get_source(), 0);

        // the audio thread pushes two blocks to the Master
        let a = vec![0.5f32; 256];
        let b: Vec<f32> = (0..256).map(|i| (i as f32 / 256.0) - 0.5).collect();
        tap.push(0, &a, Some(&b), 256);
        tap.push(0, &b, Some(&a), 256);
        logger.tick();
        assert!((logger.seconds_written() - 512.0 / 48000.0).abs() < 1e-9);

        let path = logger.current_file().to_path_buf();
        logger.stop();
        assert!(!logger.is_logging());
        assert_eq!(tap.get_source(), OFF);

        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 48000);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 512 * 6);
        assert_eq!(bytes.len(), 44 + 512 * 6);
        // the first sample (0.5) as 24-bit
        let first = i32::from_le_bytes([bytes[44], bytes[45], bytes[46], 0]);
        assert_eq!(first, (0.5f32 * 8_388_607.0).round() as i32);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_logger_rejects_a_bad_rate_and_keeps_no_file() {
        let dir = unique_dir("logger-bad");
        let tap = AudioCapture::new();
        let mut logger = AudioLogger::new(&tap);
        assert!(!logger.start(&dir, 0.0));
        assert!(!logger.is_logging());
    }
}

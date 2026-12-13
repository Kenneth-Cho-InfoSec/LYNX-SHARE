//! Minimal WAV reader for the tools, port of tools/WavReader.h.
//!
//! The C++ reader also decodes WavPack, FL's Ogg Vorbis and MP3. Those decoders are not
//! ported into this workspace yet, so a compressed file is reported as unreadable (the same
//! `None` the C++ returns when its decoder rejects a file).
//!
//! shortcut: compressed WAVs (WavPack/Ogg/MP3) return None, extend when the decoders land in lynx-core.

use std::path::Path;

use lynx_engine::audio_edit::decode_wav_extras;

#[derive(Clone, Debug, Default)]
pub struct SampleData {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub loop_start: i64,
    pub loop_end: i64,
    pub marker_starts: Vec<i64>,
    pub acid_beats: f32,
}

impl SampleData {
    pub fn frames(&self) -> usize {
        self.left.len()
    }

    /// The mono mix the tools analyse: a mono file's right channel is its left, as in the C++
    /// `rightData()`.
    pub fn mono(&self) -> Vec<f32> {
        let right = if self.right.is_empty() { &self.left } else { &self.right };
        (0..self.frames()).map(|i| 0.5 * (self.left[i] + right[i])).collect()
    }
}

fn u16le(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

pub fn read_wav(path: &Path) -> Option<SampleData> {
    let d = std::fs::read(path).ok()?;

    if d.len() >= 4 && &d[0..4] == b"wvpk" {
        return None; // WavPack decoder not ported
    }
    let ogg_wav = d.len() >= 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WAVE" && d.windows(4).any(|w| w == b"OggS");
    if ogg_wav || d.starts_with(b"OggS") {
        return None; // Ogg Vorbis decoder not ported
    }
    if d.len() >= 3 && (&d[0..3] == b"ID3" || (d[0] == 0xFF && d[1] & 0xE0 == 0xE0)) {
        return None; // MP3 decoder not ported
    }

    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return None;
    }

    let mut format: u16 = 0;
    let mut channels: u16 = 0;
    let mut bits: u16 = 0;
    let mut rate: u32 = 0;
    let mut data: Option<&[u8]> = None;
    let mut loop_start: i64 = -1;
    let mut loop_end: i64 = -1;

    let mut pos = 12usize;
    while pos + 8 <= d.len() {
        let size = u32le(&d, pos + 4) as usize;
        let body = pos + 8;

        if &d[pos..pos + 4] == b"fmt " && body + 16 <= d.len() {
            format = u16le(&d, body);
            channels = u16le(&d, body + 2);
            rate = u32le(&d, body + 4);
            bits = u16le(&d, body + 14);
            if format == 0xFFFE && size >= 26 {
                format = u16le(&d, body + 24);
            }
        } else if &d[pos..pos + 4] == b"smpl" && size >= 60 && body + 60 <= d.len() && u32le(&d, body + 28) > 0 {
            loop_start = u32le(&d, body + 44) as i64;
            loop_end = u32le(&d, body + 48) as i64 + 1;
        } else if &d[pos..pos + 4] == b"data" {
            let end = (body + size).min(d.len());
            data = Some(&d[body..end]);
        }

        pos = body + size + (size & 1);
    }

    let data = data?;
    if channels == 0 || rate == 0 || bits == 0 || (format != 1 && format != 3) {
        return None;
    }

    let bytes_per_sample = (bits / 8) as usize;
    let frames = data.len() / (bytes_per_sample * channels as usize);
    let mut sample = SampleData {
        sample_rate: rate,
        ..Default::default()
    };
    if loop_start >= 0 && loop_end > loop_start && loop_end <= frames as i64 {
        sample.loop_start = loop_start;
        sample.loop_end = loop_end;
    }
    sample.left.resize(frames, 0.0);
    if channels > 1 {
        sample.right.resize(frames, 0.0);
    }

    let read = |p: &[u8]| -> f32 {
        if format == 3 && bits == 32 {
            return f32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        }
        match bits {
            8 => (p[0] as i32 - 128) as f32 / 128.0,
            16 => i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0,
            24 => {
                let v = i32::from_le_bytes([0, p[0], p[1], p[2]]);
                v as f32 / 2147483648.0
            }
            32 => i32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f32 / 2147483648.0,
            _ => 0.0,
        }
    };

    for i in 0..frames {
        let frame = &data[i * bytes_per_sample * channels as usize..];
        sample.left[i] = read(frame);
        if channels > 1 {
            sample.right[i] = read(&frame[bytes_per_sample..]);
        }
    }

    let extras = decode_wav_extras(&d, d.len(), frames as i64);
    sample.marker_starts = extras.marker_starts;
    sample.acid_beats = extras.acid_beats;
    Some(sample)
}

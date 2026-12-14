//! Minimal WAV reader for the tools, port of tools/WavReader.h.

use std::path::Path;

use lynx_codecs::{mp3decoder, oggvorbis, wavpack};
use lynx_engine::audio_edit::decode_wav_extras;

#[derive(Clone, Debug)]
pub struct SampleData {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub loop_start: i64,
    pub loop_end: i64,
    pub marker_starts: Vec<i64>,
    pub acid_beats: f32,
}

impl Default for SampleData {
    fn default() -> Self {
        // the C++ defaults: 44.1 kHz and no loop (-1 = none)
        Self {
            sample_rate: 44100,
            left: Vec::new(),
            right: Vec::new(),
            loop_start: -1,
            loop_end: -1,
            marker_starts: Vec::new(),
            acid_beats: 0.0,
        }
    }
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

    // WavPack (.wv from FL's packs)
    if d.len() >= 4 && &d[0..4] == b"wvpk" {
        let audio = wavpack::decode_wavpack(&d)?;
        let mut channels = audio.channels;
        let mut sample = SampleData {
            sample_rate: audio.sample_rate as u32,
            ..Default::default()
        };
        if !channels.is_empty() {
            sample.left = channels.remove(0);
        }
        if !channels.is_empty() {
            sample.right = channels.remove(0);
        }
        return Some(sample);
    }

    // FL's Ogg Vorbis samples (WAV with an Ogg "data" chunk, or plain .ogg), like the app's SampleLibrary
    if oggvorbis::is_ogg_wav(&d) || oggvorbis::is_ogg_stream(&d) {
        let audio = oggvorbis::decode(&d)?;
        if audio.sample_rate <= 0 || audio.data.is_empty() || audio.data[0].is_empty() {
            return None;
        }
        let mut data = audio.data;
        let mut sample = SampleData {
            sample_rate: audio.sample_rate as u32,
            ..Default::default()
        };
        sample.left = data.remove(0);
        if !data.is_empty() {
            sample.right = data.remove(0);
        }
        return Some(sample);
    }

    // MP3 (round 157b: the app's reader, with FL's timing)
    let head = &d[..d.len().min(1 << 16)];
    if mp3decoder::looks_like_mp3(head) {
        let audio = mp3decoder::decode(&d, mp3decoder::Timing::FlStudio)?;
        return Some(SampleData {
            sample_rate: audio.info.sample_rate as u32,
            left: audio.left,
            right: audio.right,
            ..Default::default()
        });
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
            // the subformat GUID's first 2 bytes; a truncated chunk must not read past the file
            if format == 0xFFFE && size >= 26 && body + 26 <= d.len() {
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
    if bytes_per_sample == 0 {
        return None; // bits < 8: the C++ reader divides by zero here
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    // the same fixtures lynx-codecs decodes; the C++ reader takes them through the same decoders
    const WV: &[u8] = include_bytes!("../../lynx-codecs/tests/fixtures/stereo16.wv");
    const OGG: &[u8] = include_bytes!("../../lynx-codecs/tests/fixtures/tone.ogg");
    const MP3: &[u8] = include_bytes!("../../lynx-codecs/tests/fixtures/cbr128_header.mp3");

    fn read_bytes(bytes: &[u8], name: &str) -> Option<SampleData> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lynx-tools-wav-{}-{n}-{name}",
            std::process::id()
        ));
        std::fs::write(&path, bytes).unwrap();
        let out = read_wav(&path);
        let _ = std::fs::remove_file(&path);
        out
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(body);
        if body.len() & 1 == 1 {
            v.push(0);
        }
        v
    }

    fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut body = b"WAVE".to_vec();
        for c in chunks {
            body.extend_from_slice(c);
        }
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(&body);
        v
    }

    fn fmt_chunk(format: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&format.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * channels as u32 * (bits as u32 / 8)).to_le_bytes());
        b.extend_from_slice(&(channels * (bits / 8)).to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        chunk(b"fmt ", &b)
    }

    fn pcm(data: &[u8], format: u16, channels: u16, bits: u16) -> Option<SampleData> {
        read_bytes(
            &riff(&[fmt_chunk(format, channels, 44100, bits), chunk(b"data", data)]),
            "pcm",
        )
    }

    #[test]
    fn decodes_each_pcm_bit_depth() {
        let s = pcm(&[0x80, 0xFF, 0x00], 1, 1, 8).unwrap();
        assert_eq!(s.left, vec![0.0, 127.0 / 128.0, -1.0]);

        let s = pcm(&[0x00, 0x80, 0xFF, 0x7F], 1, 1, 16).unwrap();
        assert_eq!(s.left, vec![-1.0, 32767.0 / 32768.0]);

        let s = pcm(&[0x00, 0x00, 0x80, 0xFF, 0xFF, 0x7F], 1, 1, 24).unwrap();
        assert_eq!(s.left[0], -1.0);
        assert!(s.left[1] > 0.999_999);

        let s = pcm(&[0x00, 0x00, 0x00, 0x80, 0xFF, 0xFF, 0xFF, 0x7F], 1, 1, 32).unwrap();
        assert_eq!(s.left[0], -1.0);
        assert!(s.left[1] > 0.999_999);

        // a depth that is not a byte multiple still moves one byte per sample; unknown widths read 0
        let s = pcm(&[1, 2, 3], 1, 1, 12).unwrap();
        assert_eq!(s.left, vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn float32_data_is_read_as_float() {
        let s = pcm(&0.5f32.to_le_bytes(), 3, 1, 32).unwrap();
        assert_eq!(s.left, vec![0.5]);

        // only float 32 is special-cased; float 64 falls through to the integer switch's default
        let s = pcm(&[0u8; 8], 3, 1, 64).unwrap();
        assert_eq!(s.left, vec![0.0]);
    }

    #[test]
    fn mono_stereo_and_multichannel() {
        let mono = pcm(&[0x00, 0x40], 1, 1, 16).unwrap();
        assert_eq!(mono.left, vec![0.5]);
        assert!(mono.right.is_empty());

        let stereo = pcm(&[0x00, 0x40, 0x00, 0x80], 1, 2, 16).unwrap();
        assert_eq!(stereo.left, vec![0.5]);
        assert_eq!(stereo.right, vec![-1.0]);

        // multichannel: only the first two channels are kept, frames still count all of them
        let data = [0x00, 0x10, 0x00, 0x20, 0x00, 0x30, 0x00, 0x40, 0x00, 0x50, 0x00, 0x60];
        let multi = pcm(&data, 1, 6, 16).unwrap();
        assert_eq!(multi.frames(), 1);
        assert_eq!(multi.left, vec![0x1000 as f32 / 32768.0]);
        assert_eq!(multi.right, vec![0x2000 as f32 / 32768.0]);
    }

    #[test]
    fn odd_sample_count_keeps_whole_frames_only() {
        let s = pcm(&[0x00, 0x40, 0x00, 0x80, 0xAA, 0xBB], 1, 2, 16).unwrap();
        assert_eq!(s.frames(), 1);
        assert_eq!(s.left, vec![0.5]);
        assert_eq!(s.right, vec![-1.0]);
    }

    #[test]
    fn zero_length_data_returns_an_empty_sample() {
        let s = pcm(&[], 1, 2, 16).unwrap();
        assert_eq!(s.sample_rate, 44100);
        assert_eq!(s.frames(), 0);
        assert!(s.left.is_empty() && s.right.is_empty());
        assert_eq!((s.loop_start, s.loop_end), (-1, -1));
    }

    #[test]
    fn odd_chunk_sizes_are_padded() {
        let bytes = riff(&[
            fmt_chunk(1, 1, 44100, 8),
            chunk(b"LIST", &[1, 2, 3]),
            chunk(b"data", &[0, 1, 2]),
        ]);
        let s = read_bytes(&bytes, "odd").unwrap();
        assert_eq!(s.frames(), 3);
        assert_eq!(s.left, vec![-1.0, -127.0 / 128.0, -126.0 / 128.0]);
    }

    #[test]
    fn truncated_data_chunk_uses_the_available_bytes() {
        let mut bytes = riff(&[fmt_chunk(1, 1, 44100, 16)]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&100u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 0, 2, 0]);
        let s = read_bytes(&bytes, "truncated").unwrap();
        assert_eq!(s.frames(), 2);
        assert_eq!(s.left, vec![1.0 / 32768.0, 2.0 / 32768.0]);
    }

    #[test]
    fn unsupported_codecs_are_rejected() {
        assert!(pcm(&[0; 4], 2, 1, 16).is_none()); // MS ADPCM
        assert!(pcm(&[0; 4], 6, 1, 8).is_none()); // A-law
        assert!(pcm(&[0; 4], 0, 1, 16).is_none());
    }

    #[test]
    fn extensible_format_uses_its_subformat() {
        let extensible = |subformat: u16| {
            let mut b = vec![0u8; 40];
            b[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
            b[2..4].copy_from_slice(&1u16.to_le_bytes());
            b[4..8].copy_from_slice(&44100u32.to_le_bytes());
            b[14..16].copy_from_slice(&16u16.to_le_bytes());
            b[16..18].copy_from_slice(&22u16.to_le_bytes());
            b[18..20].copy_from_slice(&16u16.to_le_bytes());
            b[24..26].copy_from_slice(&subformat.to_le_bytes());
            chunk(b"fmt ", &b)
        };

        let bytes = riff(&[extensible(1), chunk(b"data", &[0x00, 0x40])]);
        assert_eq!(read_bytes(&bytes, "ext").unwrap().left, vec![0.5]);

        let bytes = riff(&[extensible(2), chunk(b"data", &[0; 4])]);
        assert!(read_bytes(&bytes, "ext-bad").is_none());
    }

    #[test]
    fn truncated_extensible_fmt_does_not_read_past_the_file() {
        let mut fmt = b"fmt ".to_vec();
        fmt.extend_from_slice(&26u32.to_le_bytes());
        let mut body = vec![0u8; 20];
        body[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
        fmt.extend_from_slice(&body);
        let mut bytes = riff(&[fmt]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        assert!(read_bytes(&bytes, "ext-trunc").is_none());
    }

    #[test]
    fn bits_below_a_byte_are_rejected_not_a_division_by_zero() {
        assert!(pcm(&[1, 2, 3, 4], 1, 1, 4).is_none());
    }

    #[test]
    fn missing_data_or_non_riff_is_rejected() {
        assert!(read_bytes(&riff(&[fmt_chunk(1, 1, 44100, 16)]), "no-data").is_none());
        assert!(read_bytes(b"RIFX\0\0\0\0WAVE", "rifx").is_none());
        assert!(read_bytes(b"RIFF", "short").is_none());
        assert!(read_bytes(b"", "empty").is_none());
    }

    #[test]
    fn data_chunk_before_fmt_still_reads() {
        let bytes = riff(&[chunk(b"data", &[0x00, 0x40]), fmt_chunk(1, 1, 44100, 16)]);
        assert_eq!(read_bytes(&bytes, "order").unwrap().left, vec![0.5]);
    }

    #[test]
    fn smpl_loop_is_read_and_range_checked() {
        let smpl = |start: u32, end: u32| {
            let mut b = vec![0u8; 60];
            b[28..32].copy_from_slice(&1u32.to_le_bytes()); // one loop
            b[44..48].copy_from_slice(&start.to_le_bytes());
            b[48..52].copy_from_slice(&end.to_le_bytes()); // inclusive
            chunk(b"smpl", &b)
        };
        let data = vec![0u8; 16]; // 8 frames

        let bytes = riff(&[fmt_chunk(1, 1, 44100, 16), smpl(1, 2), chunk(b"data", &data)]);
        let s = read_bytes(&bytes, "loop").unwrap();
        assert_eq!((s.loop_start, s.loop_end), (1, 3));

        let bytes = riff(&[fmt_chunk(1, 1, 44100, 16), smpl(0, 100), chunk(b"data", &data)]);
        let s = read_bytes(&bytes, "loop-oob").unwrap();
        assert_eq!((s.loop_start, s.loop_end), (-1, -1));
    }

    #[test]
    fn reads_wavpack() {
        let s = read_bytes(WV, "wv").expect("wavpack decodes");
        assert_eq!(s.sample_rate, 44100);
        assert!(!s.left.is_empty() && s.left.len() == s.right.len());
    }

    #[test]
    fn reads_ogg_vorbis() {
        let s = read_bytes(OGG, "ogg").expect("ogg decodes");
        assert_eq!(s.sample_rate, 22050);
        assert!(!s.left.is_empty());
    }

    #[test]
    fn zero_channels_rate_or_bits_are_rejected() {
        assert!(pcm(&[0; 4], 1, 0, 16).is_none()); // no channels
        assert!(pcm(&[0; 4], 1, 1, 0).is_none()); // no bit depth
        let bytes = riff(&[fmt_chunk(1, 1, 0, 16), chunk(b"data", &[0; 4])]);
        assert!(read_bytes(&bytes, "zero-rate").is_none()); // no sample rate
    }

    #[test]
    fn huge_chunk_sizes_are_bounded() {
        // a data chunk claiming 4 GiB reads only the bytes that are there
        let mut bytes = riff(&[fmt_chunk(1, 1, 44100, 16)]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        let s = read_bytes(&bytes, "huge-data").unwrap();
        assert_eq!(s.frames(), 2);

        // a fmt chunk claiming 4 GiB swallows the rest and leaves no usable format
        let mut bytes = riff(&[]);
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&[0; 16]);
        assert!(read_bytes(&bytes, "huge-fmt").is_none());
    }

    #[test]
    fn wavpack_malformed_input_is_rejected() {
        // magic only, shorter than a WavPack header
        assert!(read_bytes(b"wvpk", "wv-short").is_none());
        assert!(read_bytes(b"wvpk\0\0\0\0", "wv-short2").is_none());
        // a real file cut inside its header and after it
        assert!(read_bytes(&WV[..WV.len().min(33)], "wv-trunc").is_none());
        assert!(read_bytes(&WV[..WV.len().min(48)], "wv-trunc2").is_none());
    }

    #[test]
    fn ogg_malformed_input_is_rejected() {
        // page magic only, and a page header with a lacing table but no body
        assert!(read_bytes(b"OggS", "ogg-short").is_none());
        let mut huge_page = b"OggS".to_vec();
        huge_page.extend_from_slice(&[0, 0]); // version, header type
        huge_page.extend_from_slice(&[0; 8]); // granule
        huge_page.extend_from_slice(&[0; 4]); // serial
        huge_page.extend_from_slice(&[0; 4]); // sequence
        huge_page.extend_from_slice(&[0; 4]); // crc
        huge_page.push(255); // 255 lacing values
        huge_page.extend_from_slice(&[255u8; 255]); // a ~65 KiB page with no body
        assert!(read_bytes(&huge_page, "ogg-huge-page").is_none());
        // a valid stream cut before its setup headers finish
        assert!(read_bytes(&OGG[..OGG.len().min(32)], "ogg-trunc").is_none());
    }

    #[test]
    fn mp3_malformed_input_is_rejected() {
        // an ID3v2 tag with no audio frames behind it
        let mut id3 = b"ID3".to_vec();
        id3.extend_from_slice(&[4, 0, 0, 0, 0, 0, 10]); // v2.4, syncsafe size 10
        id3.extend_from_slice(&[0; 10]);
        assert!(read_bytes(&id3, "mp3-id3-only").is_none());
        // a frame header without a frame
        assert!(read_bytes(&MP3[..4], "mp3-short").is_none());
    }

    // tests/Mp3157Tests.inc reads an MP3 through the same WavReader: rate, stereo and FL's untrimmed length
    #[test]
    fn reads_mp3_with_fl_timing() {
        let s = read_bytes(MP3, "mp3").expect("mp3 decodes");
        assert_eq!(s.sample_rate, 44100);
        assert_eq!(s.left.len(), 13824);
        assert_eq!(s.right.len(), 13824);
    }
}

//! The file handling of `engine/SampleLibrary`: FL's Ogg-in-WAV samples, the reader dispatch by
//! extension and content, and the mono read the Browser's analysis uses.
//!
//! The full `SampleLibrary` (decoded-sample cache, disk streaming, time stretching) is engine
//! infrastructure built on `SampleData` in `lynx-engine`; this is the part that decides what a file is
//! and turns it into samples. `MediaPack` is already ported in `lynx-engine-host`.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::audio::DecodedAudio;
use crate::{aiff, flac, mp3_format, ncw_format, wav, wavpack_format};

pub use lynx_core::samplefiles::{
    is_sample_extension, is_system_decoded_extension, sample_file_extension_list, sample_file_wildcard,
    SAMPLE_FILE_EXTENSIONS,
};
pub use lynx_engine::audio_edit::{Cue, WavExtras};

/// The extension (lower case, without its dot) of a path.
pub fn extension_of(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((_, extension)) => extension,
        None => "",
    }
}

fn le16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// FL stores many factory samples as WAV whose "data" is an Ogg Vorbis stream (format tag
/// 0x674F/0x6750/0x6751, "Og"). JUCE's WAV reader doesn't understand this. Port of
/// `extractOggFromWav`: the data chunk's bytes, when the fmt chunk says Ogg.
pub fn extract_ogg_from_wav(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut is_ogg = false;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let size = le32(bytes, pos + 4) as usize;
        let body = pos + 8;
        if &bytes[pos..pos + 4] == b"fmt " && body + 2 <= bytes.len() {
            let tag = le16(bytes, body);
            is_ogg = matches!(tag, 0x674F | 0x6750 | 0x6751);
        } else if &bytes[pos..pos + 4] == b"data" && is_ogg {
            let available = size.min(bytes.len() - body);
            return Some(bytes[body..body + available].to_vec());
        }
        pos = body.saturating_add(size).saturating_add(size & 1);
    }
    None
}

/// Decodes a sample file the way `SampleLibrary::createReader` picks a reader, for the formats this
/// crate can decode: WAV, AIFF, FLAC, FL's Ogg (plain or inside a WAV), MP3, WavPack and NCW.
///
/// M4A / AAC need the system's decoder (macOS Core Audio, Windows Media Foundation, Linux ffmpeg),
/// which the app hands in; there is none here, so they return `None`.
pub fn decode(bytes: &[u8], extension: &str) -> Option<DecodedAudio> {
    // M4A / AAC: never tried by content (an ADTS stream could pass the MP3 reader's sniffing)
    if is_system_decoded_extension(extension) {
        return None;
    }

    // before JUCE's own Ogg reader (vorbisfile), which drops blocks in many of FL's files
    if lynx_codecs_b::is_ogg_wav(bytes) || lynx_codecs_b::is_ogg_stream(bytes) {
        if let Some(decoded) = lynx_codecs_b::decode(bytes) {
            if decoded.sample_rate > 0 && !decoded.data.is_empty() && !decoded.data[0].is_empty() {
                return Some(DecodedAudio {
                    sample_rate: decoded.sample_rate as f64,
                    bits_per_sample: 32,
                    uses_floating_point_data: true,
                    channels: decoded.data,
                });
            }
        }
    }

    // then the readers by content (the C++ asks each registered format in turn)
    if wav::is_wav(bytes) {
        if let Some(audio) = wav::decode(bytes) {
            return Some(audio);
        }
    }
    if flac::is_flac(bytes) {
        if let Some(audio) = flac::decode(bytes) {
            return Some(audio);
        }
    }
    if aiff::is_aiff(bytes) {
        if let Some(audio) = aiff::decode(bytes) {
            return Some(audio);
        }
    }
    if mp3_format::looks_like_mp3(bytes) {
        if let Some(sample) = mp3_format::decode(bytes) {
            return Some(sample.audio);
        }
    }
    if let Some(audio) = wavpack_format::decode(bytes) {
        return Some(audio);
    }
    if let Some(audio) = ncw_format::decode(bytes) {
        return Some(audio);
    }

    // a misleading extension (e.g. an Ogg saved as .wav): the Ogg inside the WAV's data chunk
    if let Some(ogg) = extract_ogg_from_wav(bytes) {
        if let Some(decoded) = lynx_codecs_b::decode(&ogg) {
            if !decoded.data.is_empty() {
                return Some(DecodedAudio {
                    sample_rate: decoded.sample_rate as f64,
                    bits_per_sample: 32,
                    uses_floating_point_data: true,
                    channels: decoded.data,
                });
            }
        }
    }
    None
}

/// Reads and decodes a sample file; the extension comes from the path. `None` when the file is
/// missing or cannot be read.
pub fn decode_file(path: &Path) -> Option<DecodedAudio> {
    let bytes = std::fs::read(path).ok()?;
    decode(&bytes, extension_of(&path.to_string_lossy()))
}

/// [`read_mono`] for a file on disk.
pub fn read_mono_file(path: &Path, seconds: f64) -> Option<(Vec<f32>, f64)> {
    let bytes = std::fs::read(path).ok()?;
    read_mono(&bytes, extension_of(&path.to_string_lossy()), seconds)
}

/// The file's first `seconds` mixed to mono, read straight from the file: nothing is cached or kept.
/// Port of `SampleLibrary::readMono`. Returns the mono samples and the file's rate.
pub fn read_mono(bytes: &[u8], extension: &str, seconds: f64) -> Option<(Vec<f32>, f64)> {
    let audio = decode(bytes, extension)?;
    if audio.sample_rate <= 0.0 || audio.num_channels() == 0 || audio.frames() == 0 {
        return None;
    }
    let channels = audio.num_channels().min(8);
    let frames = audio
        .frames()
        .min((seconds * audio.sample_rate) as usize)
        .min(1 << 26);
    let mut mono = vec![0.0f32; frames];
    for c in 0..channels {
        let data = &audio.channels[c];
        for (m, v) in mono.iter_mut().zip(data.iter().take(frames)) {
            *m += v / channels as f32;
        }
    }
    Some((mono, audio.sample_rate))
}

/// The whole file's length in seconds and the first `seconds` as mono, for the loop analysis
/// (`SampleLibrary::readForAnalysis`).
pub fn read_for_analysis(bytes: &[u8], extension: &str, seconds: f64) -> Option<(Vec<f32>, f64, f64)> {
    let audio = decode(bytes, extension)?;
    if audio.sample_rate <= 0.0 || audio.num_channels() == 0 || audio.frames() == 0 {
        return None;
    }
    let total = audio.frames() as f64 / audio.sample_rate;
    let (mono, rate) = read_mono(bytes, extension, seconds)?;
    Some((mono, rate, total))
}

/// Result of [`read_for_analysis_with_extras`], matching `SampleLibrary::readForAnalysis` in C++:
/// mono samples, rate, total file duration, and WAV cue/acid/slice extras.
pub struct AnalysisSample {
    pub mono: Vec<f32>,
    pub sample_rate: f64,
    pub total_seconds: f64,
    pub extras: WavExtras,
}

fn is_wanted_wav_extra_chunk(id: &[u8; 4]) -> bool {
    id == b"cue " || id == b"LIST" || id == b"acid" || id == b"strc"
}

/// A WAV's cue points / regions, slice markers, and ACID beats (`SampleLibrary::readWavExtras`),
/// scanning only the metadata chunks (`cue `, `LIST`, `acid`, `strc`) without decoding audio.
pub fn read_wav_extras(bytes: &[u8], frames: i64) -> WavExtras {
    if !wav::is_wav(bytes) || frames <= 0 {
        return WavExtras::default();
    }
    let mut riff = bytes[..12].to_vec();
    let mut pos = 12usize;
    for _ in 0..256 {
        if pos + 8 > bytes.len() {
            break;
        }
        let id: [u8; 4] = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let len = le32(bytes, pos + 4) as usize;
        let body = pos + 8;
        let next = body.saturating_add(len).saturating_add(len & 1);
        if is_wanted_wav_extra_chunk(&id) && len <= (1 << 20) && body + len <= bytes.len() {
            riff.extend_from_slice(&bytes[pos..pos + 8]);
            riff.extend_from_slice(&bytes[body..body + len]);
            if len & 1 != 0 {
                riff.push(0);
            }
        }
        if next > bytes.len() {
            break;
        }
        pos = next;
    }
    if riff.len() <= 12 {
        return WavExtras::default();
    }
    lynx_engine::audio_edit::decode_wav_extras(&riff, riff.len(), frames)
}

/// Streaming version of [`read_wav_extras`] for a file on disk: seeks past `data` without reading it.
pub fn read_wav_extras_file(path: &Path, frames: i64) -> WavExtras {
    if !extension_of(&path.to_string_lossy()).eq_ignore_ascii_case("wav") || frames <= 0 {
        return WavExtras::default();
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return WavExtras::default();
    };
    let Ok(total) = file.metadata().map(|m| m.len()) else {
        return WavExtras::default();
    };
    let mut riff = vec![0u8; 12];
    if file.read_exact(&mut riff).is_err() || !wav::is_wav(&riff) {
        return WavExtras::default();
    }
    let mut pos = 12u64;
    for _ in 0..256 {
        if pos + 8 > total {
            break;
        }
        let mut h = [0u8; 8];
        if file.read_exact(&mut h).is_err() {
            break;
        }
        let id = [h[0], h[1], h[2], h[3]];
        let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64;
        let body = pos + 8;
        let next = body.saturating_add(len).saturating_add(len & 1);
        if is_wanted_wav_extra_chunk(&id) && len <= (1 << 20) && body + len <= total {
            let at = riff.len();
            riff.extend_from_slice(&h);
            riff.resize(at + 8 + len as usize + (len as usize & 1), 0);
            if file.read_exact(&mut riff[at + 8..at + 8 + len as usize]).is_err() {
                break;
            }
            if len & 1 != 0 && file.seek(SeekFrom::Start(next)).is_err() {
                break;
            }
        } else if next > total || file.seek(SeekFrom::Start(next)).is_err() {
            break;
        }
        pos = next;
    }
    if riff.len() <= 12 {
        return WavExtras::default();
    }
    lynx_engine::audio_edit::decode_wav_extras(&riff, riff.len(), frames)
}

/// [`read_for_analysis`] with WAV cue/acid/slice extras populated when the file is a WAV.
pub fn read_for_analysis_with_extras(bytes: &[u8], extension: &str, seconds: f64) -> Option<AnalysisSample> {
    let (mono, sample_rate, total_seconds) = read_for_analysis(bytes, extension, seconds)?;
    let extras = if extension.eq_ignore_ascii_case("wav") {
        let frames = (total_seconds * sample_rate).round() as i64;
        read_wav_extras(bytes, frames)
    } else {
        WavExtras::default()
    };
    Some(AnalysisSample {
        mono,
        sample_rate,
        total_seconds,
        extras,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(id);
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(body);
        if body.len() & 1 != 0 {
            v.push(0);
        }
        v
    }

    fn wav_with(format_tag: u16, data: &[u8]) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&format_tag.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&176400u32.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        let mut body = b"WAVE".to_vec();
        body.extend(riff_chunk(b"fmt ", &fmt));
        body.extend(riff_chunk(b"data", data));
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn extracts_the_ogg_data_chunk() {
        let ogg = b"OggS\0fake vorbis bytes";
        let wav = wav_with(0x674F, ogg);
        assert_eq!(extract_ogg_from_wav(&wav).as_deref(), Some(&ogg[..]));

        // a normal PCM WAV has no Ogg inside
        assert!(extract_ogg_from_wav(&wav_with(1, &[0, 0, 0, 0])).is_none());
        assert!(extract_ogg_from_wav(b"not a wav").is_none());
        // a data chunk shorter than its declared size is cut at the file's end
        let mut short = wav_with(0x6750, b"OggSabc");
        short.truncate(short.len() - 2);
        assert_eq!(extract_ogg_from_wav(&short).as_deref(), Some(&b"OggSab"[..]));
    }

    #[test]
    fn extension_helpers() {
        assert_eq!(extension_of("/a/b/sample.WAV"), "WAV");
        assert_eq!(extension_of("C:\\packs\\x.wv"), "wv");
        assert_eq!(extension_of("noext"), "");
        assert!(is_sample_extension("wv"));
        assert!(!is_sample_extension("mid"));
        assert!(is_system_decoded_extension("m4a"));
    }

    #[test]
    fn decodes_an_mp3_sample_and_reads_it_mono() {
        let bytes = include_bytes!("../../lynx-codecs/tests/fixtures/cbr128_header.mp3");
        let audio = decode(bytes, "mp3").expect("decodes");
        assert_eq!(audio.num_channels(), 2);
        let (mono, rate) = read_mono(bytes, "mp3", 0.1).expect("reads");
        assert_eq!(rate, 44100.0);
        assert_eq!(mono.len(), (0.1 * 44100.0) as usize);
        assert!(mono.iter().any(|v| *v != 0.0));

        let (analysis, rate, total) = read_for_analysis(bytes, "mp3", 0.1).expect("reads");
        assert_eq!(rate, 44100.0);
        assert_eq!(analysis.len(), mono.len());
        assert!(total > 0.1);
    }

    #[test]
    fn system_decoded_extensions_need_the_app_decoder() {
        assert!(decode(b"\0\0\0\0", "m4a").is_none());
        assert!(decode(b"\0\0\0\0", "aac").is_none());
        // WAV is decoded by this crate now; unknown bytes still yield None.
        assert!(decode(b"\0\0\0\0", "wav").is_none());
    }

    #[test]
    fn empty_and_truncated_sample_files_are_none() {
        for ext in ["", "wav", "aif", "aiff", "flac", "mp3", "wv", "ncw", "ogg"] {
            assert!(decode(&[], ext).is_none(), "empty {ext}");
            assert!(read_mono(&[], ext, 1.0).is_none(), "mono {ext}");
            assert!(read_for_analysis(&[], ext, 1.0).is_none(), "analysis {ext}");
        }
        assert!(extract_ogg_from_wav(&[]).is_none());

        let tone = include_bytes!("../tests/fixtures/tone.wav");
        for cut in [0, 4, 12, 16, 20, 24, 40, 44, tone.len() / 2, tone.len() - 1] {
            let part = &tone[..cut.min(tone.len())];
            let _ = decode(part, "wav");
            let _ = read_mono(part, "wav", 0.1);
            let _ = read_for_analysis(part, "wav", 0.1);
            let _ = read_for_analysis_with_extras(part, "wav", 0.1);
        }
    }

    #[test]
    fn read_wav_extras_survives_malformed_chunks() {
        let x = read_wav_extras(&[], 100);
        assert!(x.marker_starts.is_empty() && x.acid_beats == 0.0);
        // a chunk claiming more bytes than the file has
        let mut w = wav_with(1, &[0; 4]);
        w.extend_from_slice(b"acid");
        w.extend_from_slice(&u32::MAX.to_le_bytes());
        let x = read_wav_extras(&w, 2);
        assert!(x.marker_starts.is_empty() && x.acid_beats == 0.0);
        // an odd-sized unknown chunk before a real acid chunk
        let mut w = wav_with(1, &[0; 4]);
        w.extend(riff_chunk(b"JUNK", &[1, 2, 3]));
        let mut acid = vec![0u8; 24];
        acid[12..16].copy_from_slice(&4u32.to_le_bytes());
        w.extend(riff_chunk(b"acid", &acid));
        assert_eq!(read_wav_extras(&w, 1).acid_beats, 4.0);
    }

    #[test]
    fn decodes_real_wav_fixture() {
        let wav = include_bytes!("../tests/fixtures/tone.wav");
        let d = decode(wav, "wav").expect("wav decodes");
        assert_eq!(d.sample_rate, 44100.0);
        assert_eq!(d.num_channels(), 2);
        assert_eq!(d.bits_per_sample, 16);
        assert!(d.frames() > 0);
    }

    #[test]
    fn content_wins_over_a_wrong_extension() {
        let mp3 = include_bytes!("../../lynx-codecs/tests/fixtures/cbr128_header.mp3");
        assert!(decode(mp3, "wav").is_some());
        assert!(decode(mp3, "").is_some());
        // a system-decoded extension is never tried by content
        assert!(decode(mp3, "m4a").is_none());

        let wv: &[u8] = include_bytes!("../tests/fixtures/tone.wv");
        assert!(decode(wv, "mp3").is_some());
        assert!(decode(wv, "wav").is_some());
    }

    #[test]
    fn missing_files_are_none() {
        let missing = std::path::Path::new("/nonexistent/lynx-formats-d/missing.wav");
        assert!(decode_file(missing).is_none());
        assert!(read_mono_file(missing, 0.1).is_none());
        // a file that exists but is not audio
        let path = std::env::temp_dir().join(format!("lynx-formats-d-junk-{}.wav", std::process::id()));
        std::fs::write(&path, b"RIFF\0\0\0\0WAVEjunk").unwrap();
        assert!(decode_file(&path).is_none());
        assert!(read_mono_file(&path, 0.1).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reads_wav_extras_cue_and_acid() {
        let mut wav = wav_with(1, &[0u8; 4 * 441]); // 441 frames stereo 16-bit
        // Append an "acid" chunk (24 bytes): beats=8 (u32 at offset 12), tempo=128.0 (f32 at offset 20)
        let mut acid = vec![0u8; 24];
        acid[12..16].copy_from_slice(&8u32.to_le_bytes());
        acid[20..24].copy_from_slice(&128.0f32.to_le_bytes());
        let acid_chunk = riff_chunk(b"acid", &acid);
        // Append a "cue " chunk with 1 cue at frame 100
        let mut cue = Vec::new();
        cue.extend_from_slice(&1u32.to_le_bytes()); // dwCuePoints
        cue.extend_from_slice(&1u32.to_le_bytes()); // dwName
        cue.extend_from_slice(&100u32.to_le_bytes()); // dwPosition
        cue.extend_from_slice(b"data");
        cue.extend_from_slice(&0u32.to_le_bytes());
        cue.extend_from_slice(&0u32.to_le_bytes());
        cue.extend_from_slice(&100u32.to_le_bytes()); // dwSampleOffset
        let cue_chunk = riff_chunk(b"cue ", &cue);

        let body_len = u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]) as usize + acid_chunk.len() + cue_chunk.len();
        wav[4..8].copy_from_slice(&(body_len as u32).to_le_bytes());
        wav.extend_from_slice(&acid_chunk);
        wav.extend_from_slice(&cue_chunk);

        let x = read_wav_extras(&wav, 441);
        assert_eq!(x.acid_beats, 8.0);
        assert_eq!(x.marker_starts, vec![100]);

        let analysis = read_for_analysis_with_extras(&wav, "wav", 1.0).expect("analysis");
        assert_eq!(analysis.extras.acid_beats, 8.0);
        assert_eq!(analysis.extras.marker_starts, vec![100]);

        let path = std::env::temp_dir().join(format!("lynx-formats-d-extras-{}.wav", std::process::id()));
        std::fs::write(&path, &wav).unwrap();
        let file_x = read_wav_extras_file(&path, 441);
        assert_eq!(file_x.acid_beats, 8.0);
        assert_eq!(file_x.marker_starts, vec![100]);
        let _ = std::fs::remove_file(&path);
    }
}

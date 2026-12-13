//! MP3 (and MPEG-1/2 Layer I/II) audio for the sample library, read-only, through `lynx-codecs`'
//! minimp3 decoder with FL Studio's timing. Port of `src/engine/Mp3Format.{h,cpp}`; it replaces JUCE's
//! MP3AudioFormat, which glitched on many real files and got lengths wrong.

use crate::audio::DecodedAudio;
use lynx_codecs::mp3decoder::{self, Timing, DECODER_ID};

pub const FORMAT_NAME: &str = "MP3 file (LYNX)";
pub const EXTENSIONS: [&str; 3] = ["mp3", "mp2", "mpga"];

/// The `metadataValues` the C++ reader exposes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    pub layer: i32,
    pub first_bitrate_kbps: i32,
    pub header_frame_samples: i32,
    pub encoder_delay: i32,
    pub encoder_padding: i32,
}

/// A decoded MP3 file and its stream metadata.
#[derive(Clone, Debug, Default)]
pub struct Mp3Sample {
    pub audio: DecodedAudio,
    pub metadata: Metadata,
}

/// The decoder's name for cache keys.
pub const fn decoder_id() -> &'static str {
    DECODER_ID
}

/// A quick look at the file's head: whether the MP3 reader should try it.
pub fn looks_like_mp3(head: &[u8]) -> bool {
    mp3decoder::looks_like_mp3(head)
}

/// Decodes a whole file with FL Studio's timing. `None` when no audio frame was found.
pub fn decode(file: &[u8]) -> Option<Mp3Sample> {
    let decoded = mp3decoder::decode(file, Timing::FlStudio)?;
    if decoded.left.is_empty() {
        return None;
    }
    let channels = if decoded.right.is_empty() {
        vec![decoded.left]
    } else {
        vec![decoded.left, decoded.right]
    };
    Some(Mp3Sample {
        audio: DecodedAudio {
            sample_rate: decoded.info.sample_rate as f64,
            bits_per_sample: 32,
            uses_floating_point_data: true,
            channels,
        },
        metadata: Metadata {
            layer: decoded.info.layer,
            first_bitrate_kbps: decoded.info.first_bitrate_kbps,
            header_frame_samples: decoded.info.header_frame_samples,
            encoder_delay: decoded.info.encoder_delay,
            encoder_padding: decoded.info.encoder_padding,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The decoder itself is tested in `lynx-codecs` (tests/Mp3157Tests.inc). This checks the reader
    // wrapper: the whole file decodes, channels are planar, and the metadata is the stream's.
    #[test]
    fn mp3_reader_decodes_the_whole_file() {
        let bytes = include_bytes!("../../lynx-codecs/tests/fixtures/cbr128_header.mp3");
        assert!(looks_like_mp3(bytes));
        let sample = decode(bytes).expect("decodes");
        assert_eq!(sample.audio.num_channels(), 2);
        assert_eq!(sample.audio.frames(), sample.audio.channels[1].len());
        assert!(sample.audio.frames() > 10_000);
        assert_eq!(sample.audio.sample_rate, 44100.0);
        assert_eq!(sample.metadata.layer, 3);
        assert_eq!(sample.metadata.header_frame_samples, 1152);
        assert!(sample.metadata.encoder_delay > 0);
        assert_eq!(decoder_id(), "minimp3-fl-1");

        // mono
        let mono = decode(include_bytes!("../../lynx-codecs/tests/fixtures/mono96_header.mp3")).expect("decodes");
        assert_eq!(mono.audio.num_channels(), 1);
    }

    #[test]
    fn mp3_reader_rejects_other_formats() {
        assert!(!looks_like_mp3(b"RIFF\0\0\0\0WAVE"));
        assert!(decode(&[0u8; 100]).is_none());
        assert!(decode(b"RIFF\0\0\0\0WAVEfmt ").is_none());
    }

    #[test]
    fn mp3_reader_never_panics_on_truncated_or_mutated_files() {
        let full = include_bytes!("../../lynx-codecs/tests/fixtures/vbr_header.mp3");
        for cut in [0, 1, 2, 3, 4, 10, 100, 1152, full.len() / 2, full.len() - 1] {
            let part = &full[..cut.min(full.len())];
            let _ = looks_like_mp3(part);
            let _ = decode(part);
        }
        // missing file: no bytes at all
        assert!(decode(&[]).is_none());
        let mut seed = 42u32;
        for _ in 0..300 {
            let mut v = full.to_vec();
            let n = 1 + (seed % 8) as usize;
            for _ in 0..n {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = (seed as usize) % v.len();
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                v[at] = seed as u8;
            }
            let _ = decode(&v); // never panics
        }
    }
}

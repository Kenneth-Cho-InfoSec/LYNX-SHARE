//! Format detection and dispatch over the decoders in this crate.

use crate::mp3decoder::{self, Timing};
use crate::{flac, oggvorbis, wavpack};

/// Identifies this decoder set in the sample library's disk cache keys.
pub const DECODER_ID: &str = "lynx-codecs-1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mp3,
    OggVorbis,
    WavPack,
    Flac,
}

/// Decoded audio, planar channels in −1..1 (or the source's float range).
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    pub sample_rate: f64,
    pub channels: Vec<Vec<f32>>,
}

/// What the bytes are, by signature (Ogg-in-WAV included). `None` for
/// anything this crate cannot decode.
pub fn detect(data: &[u8]) -> Option<Format> {
    if flac::looks_like_flac(data) {
        Some(Format::Flac)
    } else if data.len() >= 4 && &data[..4] == b"wvpk" {
        Some(Format::WavPack)
    } else if oggvorbis::is_ogg_stream(data) || oggvorbis::is_ogg_wav(data) {
        Some(Format::OggVorbis)
    } else if mp3decoder::looks_like_mp3(data) {
        Some(Format::Mp3)
    } else {
        None
    }
}

/// Decodes any format this crate knows, or `None`.
pub fn decode(data: &[u8]) -> Option<DecodedAudio> {
    match detect(data)? {
        Format::Flac => {
            let d = flac::decode_f32(data)?;
            Some(DecodedAudio { sample_rate: d.sample_rate as f64, channels: d.data })
        }
        Format::WavPack => {
            let d = wavpack::decode_wavpack(data)?;
            Some(DecodedAudio { sample_rate: d.sample_rate, channels: d.channels })
        }
        Format::OggVorbis => {
            let d = oggvorbis::decode(data)?;
            Some(DecodedAudio { sample_rate: d.sample_rate as f64, channels: d.data })
        }
        Format::Mp3 => {
            let d = mp3decoder::decode(data, Timing::FlStudio)?;
            let mut channels = vec![d.left];
            if !d.right.is_empty() {
                channels.push(d.right);
            }
            Some(DecodedAudio { sample_rate: d.info.sample_rate as f64, channels })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAC: &[u8] = include_bytes!("../tests/fixtures/flac_s16_l5.flac");
    const WV: &[u8] = include_bytes!("../tests/fixtures/stereo16.wv");
    const OGG: &[u8] = include_bytes!("../tests/fixtures/tone.ogg");
    const MP3: &[u8] = include_bytes!("../tests/fixtures/cbr128_header.mp3");

    #[test]
    fn detects_each_format() {
        assert_eq!(detect(FLAC), Some(Format::Flac));
        assert_eq!(detect(WV), Some(Format::WavPack));
        assert_eq!(detect(OGG), Some(Format::OggVorbis));
        assert_eq!(detect(MP3), Some(Format::Mp3));
        assert_eq!(detect(b"RIFF....WAVEfmt "), None);
        assert_eq!(detect(b"not audio at all"), None);
    }

    #[test]
    fn decodes_each_format() {
        for (data, rate) in [(FLAC, 44100.0), (WV, 44100.0), (OGG, 22050.0), (MP3, 44100.0)] {
            let d = decode(data).expect("decodes");
            assert_eq!(d.sample_rate, rate);
            assert!(!d.channels.is_empty());
            assert!(d.channels.iter().all(|c| !c.is_empty()));
        }
        let f = decode(FLAC).unwrap();
        let direct = flac::decode_f32(FLAC).unwrap();
        assert_eq!(f.channels, direct.data);
    }
}

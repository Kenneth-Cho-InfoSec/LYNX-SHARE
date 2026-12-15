//! Port of `src/engine/WavPackFormat.{h,cpp}`: WavPack (.wv) as an audio format reader.
//!
//! The WavPack decoder (`core/WavPack.h`) is behind [`WavPackDecoder`] (this crate has no WavPack
//! decoder yet); the whole-file read and the channel reading are here.

use crate::audio_format::{AudioReader, ChannelsReader, InputStream};

/// `DecodedAudio`.
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    pub sample_rate: f64,
    pub channels: Vec<Vec<f32>>,
}

pub trait WavPackDecoder {
    fn decode(&self, bytes: &[u8]) -> Option<DecodedAudio>;
}

pub const FORMAT_NAME: &str = "WavPack";
pub const EXTENSIONS: &str = ".wv";

pub fn create_reader_for(
    source: Option<&mut dyn InputStream>,
    delete_stream_if_opening_fails: bool,
    decoder: &dyn WavPackDecoder,
) -> Option<Box<dyn AudioReader>> {
    let source = source?;
    let bytes = source.read_into_memory(usize::MAX);
    match decoder.decode(&bytes) {
        Some(audio) if !audio.channels.is_empty() => Some(Box::new(ChannelsReader {
            channels: audio.channels,
            sample_rate: audio.sample_rate,
            bits_per_sample: 32,
            metadata: Vec::new(),
        })),
        _ => {
            if !delete_stream_if_opening_fails {
                source.set_position(0); // the caller will try another format with the same stream
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_format::MemoryStream;

    struct Decoder;
    impl WavPackDecoder for Decoder {
        fn decode(&self, bytes: &[u8]) -> Option<DecodedAudio> {
            bytes.starts_with(b"wvpk").then(|| DecodedAudio {
                sample_rate: 48000.0,
                channels: vec![vec![0.0, 1.0], vec![1.0, 0.0]],
            })
        }
    }

    #[test]
    fn reads_a_wavpack_stream() {
        let data = b"wvpk data";
        let mut s = MemoryStream::new(data);
        let mut r = create_reader_for(Some(&mut s), false, &Decoder).unwrap();
        assert_eq!(r.sample_rate(), 48000.0);
        assert_eq!(r.num_channels(), 2);
        assert_eq!(r.length_in_samples(), 2);
        let mut a = [0.0f32; 2];
        let mut dest: [Option<&mut [f32]>; 1] = [Some(&mut a)];
        assert!(r.read_samples(&mut dest, 0, 0, 2));
        assert_eq!(a, [0.0, 1.0]);
    }

    #[test]
    fn a_bad_stream_is_rewound() {
        let data = b"nope";
        let mut s = MemoryStream::new(data);
        assert!(create_reader_for(Some(&mut s), false, &Decoder).is_none());
        assert_eq!(s.position(), 0);
        // with delete-if-fails the caller owns the stream: no rewind
        let mut s = MemoryStream::new(data);
        assert!(create_reader_for(Some(&mut s), true, &Decoder).is_none());
        assert_eq!(s.position(), data.len() as u64);
    }
}

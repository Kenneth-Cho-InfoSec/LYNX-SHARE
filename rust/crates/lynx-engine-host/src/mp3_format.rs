//! Port of `src/engine/Mp3Format.{h,cpp}`: MP3 / MP2 / MPGA as an audio format reader.
//!
//! The MP3 decoder (`core/Mp3Decoder.h`) is behind [`Mp3Decoder`] (this crate has no MP3 decoder yet);
//! the quick signature look, the whole-file read, the metadata and the channel reading are here.

use crate::audio_format::{AudioReader, ChannelsReader, InputStream};

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub sample_rate: f64,
    pub layer: i32,
    pub first_bitrate_kbps: i32,
    pub header_frame_samples: i32,
    pub encoder_delay: i32,
    pub encoder_padding: i32,
}

/// `mp3::Decoded`.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub info: Info,
}

pub trait Mp3Decoder {
    fn decoder_id(&self) -> &str;
    fn looks_like_mp3(&self, head: &[u8]) -> bool;
    fn decode(&self, bytes: &[u8]) -> Option<Decoded>;
}

pub const FORMAT_NAME: &str = "MP3";
pub const EXTENSIONS: &str = ".mp3 .mp2 .mpga";

pub fn create_reader_for(
    source: Option<&mut dyn InputStream>,
    delete_stream_if_opening_fails: bool,
    decoder: &dyn Mp3Decoder,
) -> Option<Box<dyn AudioReader>> {
    let source = source?;
    // a quick look first: another format's file tried by content is not read whole
    let start = source.position();
    let head = source.read_into_memory(1 << 16);
    if !decoder.looks_like_mp3(&head) {
        if !delete_stream_if_opening_fails {
            source.set_position(start);
        }
        return None;
    }
    source.set_position(start);
    let bytes = source.read_into_memory(usize::MAX);
    let decoded = decoder.decode(&bytes)?;
    if decoded.left.is_empty() {
        return None;
    }
    let mut channels = vec![decoded.left];
    if !decoded.right.is_empty() {
        channels.push(decoded.right);
    }
    let info = decoded.info;
    Some(Box::new(ChannelsReader {
        channels,
        sample_rate: info.sample_rate,
        bits_per_sample: 32,
        metadata: vec![
            ("Mp3Decoder".to_string(), decoder.decoder_id().to_string()),
            ("Mp3Layer".to_string(), info.layer.to_string()),
            ("Mp3BitrateKbps".to_string(), info.first_bitrate_kbps.to_string()),
            ("Mp3HeaderFrameSamples".to_string(), info.header_frame_samples.to_string()),
            ("Mp3EncoderDelay".to_string(), info.encoder_delay.to_string()),
            ("Mp3EncoderPadding".to_string(), info.encoder_padding.to_string()),
        ],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_format::MemoryStream;

    struct Decoder;
    impl Mp3Decoder for Decoder {
        fn decoder_id(&self) -> &str {
            "test"
        }
        fn looks_like_mp3(&self, head: &[u8]) -> bool {
            head.len() >= 2 && head[0] == 0xff && head[1] & 0xe0 == 0xe0
        }
        fn decode(&self, bytes: &[u8]) -> Option<Decoded> {
            self.looks_like_mp3(bytes).then(|| Decoded {
                left: vec![0.1, 0.2],
                right: vec![],
                info: Info { sample_rate: 44100.0, layer: 3, first_bitrate_kbps: 128, ..Default::default() },
            })
        }
    }

    #[test]
    fn a_mono_mp3_has_one_channel_and_its_metadata() {
        let data = [0xff, 0xfb, 0x00];
        let mut s = MemoryStream::new(&data);
        let r = create_reader_for(Some(&mut s), false, &Decoder).unwrap();
        assert_eq!(r.num_channels(), 1);
        assert_eq!(r.bits_per_sample(), 32);
        assert_eq!(r.metadata().iter().find(|(k, _)| k == "Mp3Layer").unwrap().1, "3");
        assert_eq!(r.metadata().iter().find(|(k, _)| k == "Mp3Decoder").unwrap().1, "test");
    }

    #[test]
    fn another_format_is_rewound() {
        let data = b"RIFF";
        let mut s = MemoryStream::new(data);
        assert!(create_reader_for(Some(&mut s), false, &Decoder).is_none());
        assert_eq!(s.position(), 0);
    }
}

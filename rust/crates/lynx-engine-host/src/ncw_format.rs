//! Port of `src/engine/NcwFormat.{h,cpp}`: Native Instruments' NCW (Kontakt's lossless compressed WAV)
//! as an audio format reader. Read-only; the whole file is decoded on open.
//!
//! The NCW decoder (`core/Ncw.h`) is behind [`NcwDecoder`] (this crate has no NCW decoder yet); the
//! reader's signature check, size limit, channel reading and stream handling are here.

use crate::audio_format::{AudioReader, ChannelsReader, InputStream};

/// `ncw::Decoded`: the file's rate, bit depth and channels.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub sample_rate: f64,
    pub bits: i32,
    pub channels: Vec<Vec<f32>>,
}

pub trait NcwDecoder {
    fn is_ncw(&self, head: &[u8]) -> bool;
    fn decode(&self, bytes: &[u8]) -> Option<Decoded>;
}

pub const FORMAT_NAME: &str = "NCW";
pub const EXTENSIONS: &str = ".ncw";

/// The format reader for `source` (the C++ takes ownership; here the caller keeps it). On failure the
/// stream is rewound when `delete_stream_if_opening_fails` is false, so another format can try it.
pub fn create_reader_for(
    source: Option<&mut dyn InputStream>,
    delete_stream_if_opening_fails: bool,
    decoder: &dyn NcwDecoder,
) -> Option<Box<dyn AudioReader>> {
    let source = source?;
    // the C++ fail(): rewind to 0 (not to `start`) when the caller keeps the stream
    let fail = |source: &mut dyn InputStream| {
        if !delete_stream_if_opening_fails {
            source.set_position(0);
        }
    };
    // the signature first, so other files are not read whole
    let start = source.position();
    let mut head = [0u8; 120];
    let n = source.read(&mut head);
    if n != head.len() || !decoder.is_ncw(&head) || source.total_length() > (1u64 << 31) {
        fail(source);
        return None;
    }
    source.set_position(start);
    let bytes = source.read_into_memory(usize::MAX);
    let Some(decoded) = decoder.decode(&bytes) else {
        fail(source);
        return None;
    };
    if decoded.channels.is_empty() {
        fail(source);
        return None;
    }
    Some(Box::new(ChannelsReader {
        channels: decoded.channels,
        sample_rate: decoded.sample_rate,
        bits_per_sample: decoded.bits,
        metadata: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_format::MemoryStream;

    struct Decoder;
    impl NcwDecoder for Decoder {
        fn is_ncw(&self, head: &[u8]) -> bool {
            head.starts_with(b"NCW")
        }
        fn decode(&self, bytes: &[u8]) -> Option<Decoded> {
            (bytes.starts_with(b"NCW"))
                .then(|| Decoded { sample_rate: 44100.0, bits: 24, channels: vec![vec![0.5, -0.5]] })
        }
    }

    #[test]
    fn reads_a_whole_ncw_file() {
        let mut data = b"NCW the file".to_vec();
        data.resize(200, 0);
        let mut s = MemoryStream::new(&data);
        let mut r = create_reader_for(Some(&mut s), false, &Decoder).unwrap();
        assert_eq!(r.sample_rate(), 44100.0);
        assert_eq!(r.bits_per_sample(), 24);
        assert_eq!(r.num_channels(), 1);
        assert_eq!(r.length_in_samples(), 2);
        let mut a = [0.0f32; 1];
        let mut dest: [Option<&mut [f32]>; 1] = [Some(&mut a)];
        assert!(r.read_samples(&mut dest, 0, 1, 1));
        assert_eq!(a, [-0.5]);
    }

    #[test]
    fn a_foreign_file_is_rewound() {
        let data = b"RIFF not ncw";
        let mut s = MemoryStream::new(data);
        assert!(create_reader_for(Some(&mut s), false, &Decoder).is_none());
        assert_eq!(s.position(), 0);
        assert!(create_reader_for(Some(&mut s), true, &Decoder).is_none());
    }

    // the C++ fail() rewinds to 0, not to the position the signature look started from
    #[test]
    fn a_foreign_file_rewinds_to_zero_not_start() {
        let data = vec![b'x'; 200];
        let mut s = MemoryStream::new(&data);
        s.set_position(5);
        assert!(create_reader_for(Some(&mut s), false, &Decoder).is_none());
        assert_eq!(s.position(), 0);
        // with delete-if-fails the caller owns the stream: no rewind (head read stays consumed)
        let mut s = MemoryStream::new(&data);
        s.set_position(5);
        assert!(create_reader_for(Some(&mut s), true, &Decoder).is_none());
        assert_eq!(s.position(), 125);
    }

    struct FailDecoder;
    impl NcwDecoder for FailDecoder {
        fn is_ncw(&self, head: &[u8]) -> bool {
            head.starts_with(b"NCW")
        }
        fn decode(&self, _bytes: &[u8]) -> Option<Decoded> {
            None
        }
    }

    struct EmptyDecoder;
    impl NcwDecoder for EmptyDecoder {
        fn is_ncw(&self, head: &[u8]) -> bool {
            head.starts_with(b"NCW")
        }
        fn decode(&self, _bytes: &[u8]) -> Option<Decoded> {
            Some(Decoded::default())
        }
    }

    // every failure path (decode, empty) goes through the C++ fail(): rewind to 0
    #[test]
    fn failed_decodes_are_rewound_to_zero() {
        let mut data = b"NCW the file".to_vec();
        data.resize(200, 0);
        let mut s = MemoryStream::new(&data);
        assert!(create_reader_for(Some(&mut s), false, &FailDecoder).is_none());
        assert_eq!(s.position(), 0);
        let mut s = MemoryStream::new(&data);
        assert!(create_reader_for(Some(&mut s), false, &EmptyDecoder).is_none());
        assert_eq!(s.position(), 0);
    }
}

//! Kontakt's NCW samples for the sample library: read-only, decodes the whole file on open. Port of
//! `src/engine/NcwFormat.{h,cpp}` (the JUCE reader is [`crate::audio::DecodedAudio`]).

use crate::audio::DecodedAudio;
use crate::ncw;

pub const FORMAT_NAME: &str = "NCW";
pub const EXTENSIONS: [&str; 1] = ["ncw"];
/// The C++ reader refuses files above this (a sample of a few hundred MB at most).
pub const MAX_FILE_SIZE: u64 = 1 << 31;

/// Decodes an NCW file. `None` when it is not NCW, too large, or does not decode.
pub fn decode(file: &[u8]) -> Option<DecodedAudio> {
    if file.len() as u64 > MAX_FILE_SIZE || !ncw::is_ncw(&file[..file.len().min(ncw::HEADER)]) {
        return None;
    }
    let decoded = ncw::decode(file);
    if !decoded.error.is_empty() || decoded.channels.is_empty() {
        return None;
    }
    Some(DecodedAudio {
        sample_rate: decoded.info.sample_rate,
        bits_per_sample: decoded.info.bits as u16,
        uses_floating_point_data: true, // (the reader hands floats)
        channels: decoded.channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_ncw_headers() {
        fn header(channels: u16, bits: u16, rate: u32, frames: u32) -> Vec<u8> {
            let mut h = vec![0u8; crate::ncw::HEADER];
            h[..8].copy_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
            h[8..10].copy_from_slice(&channels.to_le_bytes());
            h[10..12].copy_from_slice(&bits.to_le_bytes());
            h[12..16].copy_from_slice(&rate.to_le_bytes());
            h[16..20].copy_from_slice(&frames.to_le_bytes());
            h
        }

        assert!(decode(&[]).is_none());
        assert!(decode(&header(0, 16, 48000, 100)).is_none()); // no channels
        assert!(decode(&header(3, 16, 48000, 100)).is_none()); // more than stereo
        assert!(decode(&header(1, 12, 48000, 100)).is_none()); // no such depth
        assert!(decode(&header(1, 16, 0, 100)).is_none()); // no rate
        assert!(decode(&header(1, 16, 48000, 0)).is_none()); // no frames
        // a block table offset past the end of the file
        let mut h = header(1, 16, 48000, 100);
        h[0x14..0x18].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&h).is_none());
    }

    #[test]
    fn rejects_other_files_and_truncated_ncw() {
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(decode(&[0u8; 200]).is_none());
        let mut head = vec![0u8; 200];
        head[..8].copy_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
        assert!(decode(&head).is_none()); // a header alone does not decode
    }
}

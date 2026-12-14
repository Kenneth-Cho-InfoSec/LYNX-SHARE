//! WavPack (.wv) audio for the sample library: read-only, decodes the whole file on open (the .wv files
//! in FL packs are short samples). Port of `src/engine/WavPackFormat.{h,cpp}`; the decoder itself is
//! `lynx-codecs-c` (the official library, BSD).

use crate::audio::DecodedAudio;

pub const FORMAT_NAME: &str = "WavPack";
pub const EXTENSIONS: [&str; 1] = ["wv"];

/// Decodes a WavPack file. `None` when it is not WavPack, unsupported or empty.
pub fn decode(file: &[u8]) -> Option<DecodedAudio> {
    let decoded = lynx_codecs_c::decode_wavpack(file)?;
    if decoded.channels.is_empty() {
        return None;
    }
    Some(DecodedAudio {
        sample_rate: decoded.sample_rate,
        bits_per_sample: 32,
        uses_floating_point_data: true,
        channels: decoded.channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wavpack_round_trips_a_real_file() {
        let bytes: &[u8] = include_bytes!("../tests/fixtures/tone.wv");
        let audio = decode(bytes).expect("decodes");
        assert_eq!(audio.num_channels(), 2);
        assert_eq!(audio.frames(), audio.channels[1].len());
        assert!(audio.frames() > 0);
        assert_eq!(audio.sample_rate, 44100.0);
        assert!(audio.uses_floating_point_data);
        // the source is a sine: every sample in range, some energy present
        assert!(audio.channels.iter().flatten().all(|v| v.abs() <= 1.0));
        assert!(audio.channels[0].iter().any(|v| v.abs() > 0.1));
    }

    #[test]
    fn wavpack_rejects_other_files() {
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(decode(b"wvpk").is_none());
        assert!(decode(&[]).is_none());
    }

    #[test]
    fn wavpack_truncated_headers_never_panic() {
        for len in 0..64 {
            let mut v = b"wvpk".to_vec();
            v.resize(len.max(4), 0);
            let _ = decode(&v[..len]); // never panics
        }
        // a header claiming a huge block size
        let mut v = b"wvpk".to_vec();
        v.resize(32, 0);
        v[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = decode(&v);
    }

    #[test]
    fn wavpack_never_panics_on_truncated_or_mutated_files() {
        let full: &[u8] = include_bytes!("../tests/fixtures/tone.wv");
        for cut in [0, 1, 4, 8, 32, 100, full.len() / 2, full.len() - 1] {
            let _ = decode(&full[..cut.min(full.len())]);
        }
        let mut seed = 7u32;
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

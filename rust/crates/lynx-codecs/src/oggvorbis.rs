//! Port of `src/core/OggVorbis.{h,cpp}`: Ogg Vorbis decoding the way FL
//! Studio's loader does it, using the pure-Rust Vorbis decoder in
//! `lynx-codecs-b` (which ports the same page/packet loop semantics).

/// Decoded audio: one vector per channel, all the same length.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub sample_rate: i32,
    pub channels: i32,
    pub data: Vec<Vec<f32>>,
}

/// True when `bytes` is a RIFF/WAVE file whose format tag is one of FL's Ogg
/// Vorbis tags (0x674F, 0x6750, 0x6751).
pub fn is_ogg_wav(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return false;
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let chunk = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]);

        if &bytes[pos..pos + 4] == b"fmt " {
            if pos + 10 > bytes.len() {
                return false;
            }
            let tag = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
            return tag == 0x674F || tag == 0x6750 || tag == 0x6751;
        }

        // bounded, wrapping like the C++ size_t arithmetic but never looping
        let Some(next) = pos.checked_add(8 + chunk as usize + (chunk & 1) as usize) else {
            return false;
        };
        if next <= pos {
            return false;
        }
        pos = next;
    }
    false
}

/// True when `bytes` starts with an Ogg page ("OggS").
pub fn is_ogg_stream(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == b"OggS"
}

/// The last Ogg page's granule position (the stream's length in samples per
/// channel for a stream that starts at 0), or 0 when there is none to trust
/// (`lengthHint` in `core/OggVorbis.cpp`). The scan mirrors the C++ loop
/// exactly: it starts at `len - 27` (or 0 when shorter) and pre-decrements,
/// so the highest index examined is one below that start — a page header in
/// the last 27 bytes is not seen, and the first match from the end wins even
/// when its granule is untrusted (−1, or beyond 24 h at 384 kHz). In the C++
/// wrapper this only reserves decode room (`hint + 8192`, shrunk afterwards
/// when more than 16384 samples of slack remain); here it is exposed as the
/// pure size hint itself.
pub fn length_hint(bytes: &[u8]) -> usize {
    let mut at = if bytes.len() >= 27 { bytes.len() - 27 } else { 0 };
    while at > 0 {
        at -= 1;
        if &bytes[at..at + 5] == b"OggS\0" {
            let g = u64::from_le_bytes(bytes[at + 6..at + 14].try_into().unwrap());
            return if g == u64::MAX || g > 384_000 * 86_400 { 0 } else { g as usize };
        }
    }
    0
}

/// Decodes an Ogg-in-WAV file or a plain Ogg Vorbis file (the whole file's
/// bytes) as FL does. Only mono and stereo streams are accepted. `None` when
/// no Vorbis stream could be decoded.
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    let d = lynx_codecs_b::decode(bytes)?;
    Some(Decoded {
        sample_rate: d.sample_rate as i32,
        channels: d.channels as i32,
        data: d.data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OGG: &[u8] = include_bytes!("../tests/fixtures/tone.ogg");
    const REF: &[u8] = include_bytes!("../tests/fixtures/tone_stb.f32");

    fn reference() -> Vec<f32> {
        REF.chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect()
    }

    #[test]
    fn detects_streams() {
        assert!(is_ogg_stream(OGG));
        assert!(!is_ogg_stream(b"RIFF"));
        assert!(!is_ogg_stream(b""));
    }

    // A zeroed buffer with an OggS page header (version byte 0, granule at
    // +6) planted at `at`.
    fn page_at(total: usize, at: usize, granule: u64) -> Vec<u8> {
        let mut v = vec![0u8; total];
        v[at..at + 5].copy_from_slice(b"OggS\0");
        v[at + 6..at + 14].copy_from_slice(&granule.to_le_bytes());
        v
    }

    #[test]
    fn length_hint_matches_the_cpp_scan() {
        // The real fixture: the last page's granule is the sample count.
        assert_eq!(length_hint(OGG), 11025);

        // The last match wins; earlier pages are not consulted.
        let mut v = page_at(200, 40, 111);
        v[120..200].copy_from_slice(&page_at(80, 0, 222));
        assert_eq!(length_hint(&v), 222);

        // −1 (no packet ends on that page) and > 24 h at 384 kHz are not a
        // length — and still win over an earlier trusted page.
        let mut v = page_at(200, 40, 111);
        v[120..200].copy_from_slice(&page_at(80, 0, u64::MAX));
        assert_eq!(length_hint(&v), 0);
        assert_eq!(length_hint(&page_at(200, 40, 384_000 * 86_400 + 1)), 0);
        assert_eq!(length_hint(&page_at(200, 40, 384_000 * 86_400)), 384_000 * 86_400);
        assert_eq!(length_hint(&page_at(200, 40, 0)), 0);

        // No page, or a header whose version byte is not 0: no hint.
        assert_eq!(length_hint(&vec![0u8; 200]), 0);
        let mut v = page_at(200, 40, 111);
        v[44] = 1;
        assert_eq!(length_hint(&v), 0);
    }

    #[test]
    fn length_hint_scan_bounds_match_the_cpp_loop() {
        // size < 27: the loop never runs, even with OggS at 0.
        assert_eq!(length_hint(&page_at(26, 0, 77)), 0);
        // size == 27: at starts at 0 and the pre-decrement check fails at once.
        assert_eq!(length_hint(&page_at(27, 0, 77)), 0);
        // size == 28: index 0 is examined.
        assert_eq!(length_hint(&page_at(28, 0, 77)), 77);
        // A header in the last 27 bytes is above the scan start (len - 27,
        // pre-decremented), so it is missed in favour of an earlier page.
        let mut v = page_at(200, 40, 111);
        v[180..186].copy_from_slice(b"OggS\0\0");
        v[186..194].copy_from_slice(&999u64.to_le_bytes());
        assert_eq!(length_hint(&v), 111);
    }

    #[test]
    fn decodes_metadata_and_length() {
        let d = decode(OGG).expect("decodes");
        assert_eq!(d.channels, 2);
        assert_eq!(d.sample_rate, 22050);
        assert_eq!(d.data.len(), 2);
        assert_eq!(d.data[0].len(), d.data[1].len());
        assert_eq!(d.data[0].len(), 11025); // 0.5 s at 22050 Hz
    }

    #[test]
    fn pcm_matches_c_decoder_within_tolerance() {
        let d = decode(OGG).expect("decodes");
        let reference = reference();
        assert_eq!(reference.len(), d.data[0].len() * 2);
        let mut max_diff = 0.0f32;
        for i in 0..d.data[0].len() {
            for c in 0..2 {
                max_diff = max_diff.max((d.data[c][i] - reference[i * 2 + c]).abs());
            }
        }
        // Documented tolerance: absolute sample error below 1e-3 (≈ -60 dBFS).
        // The Rust decoder uses the reference MDCT, stb_vorbis a hand-unrolled one.
        assert!(max_diff < 1e-3, "max sample difference {max_diff}");
    }

    fn ogg_in_wav(tag: u16) -> Vec<u8> {
        let mut data_chunk = Vec::new();
        data_chunk.extend_from_slice(b"data");
        data_chunk.extend_from_slice(&(OGG.len() as u32).to_le_bytes());
        data_chunk.extend_from_slice(OGG);

        let mut fmt = Vec::new();
        fmt.extend_from_slice(b"fmt ");
        fmt.extend_from_slice(&16u32.to_le_bytes());
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&22050u32.to_le_bytes());
        fmt.extend_from_slice(&88200u32.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());

        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&((4 + fmt.len() + data_chunk.len()) as u32).to_le_bytes());
        riff.extend_from_slice(b"WAVE");
        riff.extend_from_slice(&fmt);
        riff.extend_from_slice(&data_chunk);
        riff
    }

    // A RIFF/WAVE file from (chunk id, payload) pairs, each chunk padded to an even size.
    fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = b"WAVE".to_vec();
        for (id, payload) in chunks {
            body.extend_from_slice(*id);
            body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            body.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn is_ogg_wav_walks_chunks_like_the_cpp() {
        let fmt = |tag: u16| {
            let mut v = tag.to_le_bytes().to_vec();
            v.resize(16, 0); // a PCM-sized fmt chunk; only the tag is read
            v
        };

        // too short, or not RIFF/WAVE: false before any chunk
        assert!(!is_ogg_wav(b""));
        assert!(!is_ogg_wav(b"RIFF\0\0\0\0WAVE"));
        assert!(!is_ogg_wav(b"RIFX\0\0\0\0WAVE"));
        assert!(!is_ogg_wav(b"RIFF\0\0\0\0WAVX"));

        // the fmt chunk is found wherever it is, after odd-sized chunks (their pad byte is skipped)
        assert!(is_ogg_wav(&riff(&[(b"fmt ", &fmt(0x674F))])));
        assert!(is_ogg_wav(&riff(&[(b"junk", &[1, 2, 3]), (b"fmt ", &fmt(0x6751))])));
        assert!(!is_ogg_wav(&riff(&[(b"fmt ", &fmt(1))])));
        assert!(!is_ogg_wav(&riff(&[(b"junk", &[1, 2, 3])]))); // no fmt chunk

        // a fmt chunk too short to hold its tag: false (pos + 10 > size)
        let mut short = b"RIFF\0\0\0\0WAVE".to_vec();
        short.extend_from_slice(b"fmt ");
        short.extend_from_slice(&1u32.to_le_bytes());
        short.push(0);
        assert!(!is_ogg_wav(&short));

        // the declared chunk size is not trusted for fmt: the tag bytes are read when present
        let mut lying = b"RIFF\0\0\0\0WAVE".to_vec();
        lying.extend_from_slice(b"fmt ");
        lying.extend_from_slice(&100u32.to_le_bytes());
        lying.extend_from_slice(&0x674Fu16.to_le_bytes());
        assert!(is_ogg_wav(&lying));

        // a bogus huge chunk size ends the walk instead of looping
        let mut huge = b"RIFF\0\0\0\0WAVE".to_vec();
        huge.extend_from_slice(b"junk");
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        huge.extend_from_slice(b"fmt ");
        huge.extend_from_slice(&0u32.to_le_bytes());
        assert!(!is_ogg_wav(&huge));
    }

    #[test]
    fn ogg_in_wav_extraction() {
        let wav = ogg_in_wav(0x674F);
        assert!(is_ogg_wav(&wav));
        let a = decode(&wav).expect("decodes Ogg-in-WAV");
        let b = decode(OGG).expect("decodes plain Ogg");
        assert_eq!(a.channels, b.channels);
        assert_eq!(a.sample_rate, b.sample_rate);
        assert_eq!(a.data, b.data);

        // other FL Ogg tags
        assert!(is_ogg_wav(&ogg_in_wav(0x6750)));
        assert!(is_ogg_wav(&ogg_in_wav(0x6751)));
        // a PCM tag is not an Ogg WAV (decode still finds the Ogg pages)
        assert!(!is_ogg_wav(&ogg_in_wav(1)));
    }

    #[test]
    fn malformed_input_never_panics() {
        for cut in (0..OGG.len()).step_by(37) {
            let _ = decode(&OGG[..cut]);
            let _ = is_ogg_wav(&OGG[..cut]);
        }
        for pos in (0..OGG.len()).step_by(101) {
            let mut bad = OGG.to_vec();
            bad[pos] ^= 0xff;
            let _ = decode(&bad);
            let _ = is_ogg_wav(&bad);
        }
        assert!(decode(&[]).is_none());
        assert!(!is_ogg_wav(&[]));
        // a RIFF with a huge chunk size must not loop forever
        let mut wav = b"RIFF\0\0\0\0WAVE".to_vec();
        wav.extend_from_slice(b"junk");
        wav.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(!is_ogg_wav(&wav));
    }
}

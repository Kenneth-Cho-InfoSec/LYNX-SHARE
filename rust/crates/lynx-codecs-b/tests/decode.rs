//! End-to-end decoding tests against a short Ogg Vorbis fixture.
//!
//! `tone.ogg` is a 0.5 s stereo 22050 Hz sine mix encoded with libvorbis;
//! `tone_stb.f32` is the interleaved f32 reference produced by the C
//! stb_vorbis decoder from `third_party/stb_vorbis`. Both decoders implement
//! the Vorbis specification, so the PCM is compared with a tolerance (the
//! Rust port uses the reference MDCT rather than stb's hand-unrolled one).

use lynx_codecs_b::{decode, decode_from, find_seek_page, is_ogg_stream, is_ogg_wav};

const OGG: &[u8] = include_bytes!("data/tone.ogg");
const REF: &[u8] = include_bytes!("data/tone_stb.f32");

fn reference() -> Vec<f32> {
    REF.chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

#[test]
fn decodes_stream_metadata_and_length() {
    let d = decode(OGG).expect("decodes");
    assert_eq!(d.channels, 2);
    assert_eq!(d.sample_rate, 22050);
    assert_eq!(d.data.len(), 2);
    // 0.5 s at 22050 Hz = 11025 samples per channel.
    assert_eq!(d.data[0].len(), 11025);
    assert_eq!(d.data[1].len(), 11025);
}

#[test]
fn pcm_matches_c_decoder_within_tolerance() {
    let d = decode(OGG).expect("decodes");
    let reference = reference();
    let frames = d.data[0].len();
    assert_eq!(reference.len(), frames * 2);

    let mut max_diff = 0.0f32;
    let mut energy = 0.0f64;
    for i in 0..frames {
        for c in 0..2 {
            let expected = reference[i * 2 + c];
            let got = d.data[c][i];
            max_diff = max_diff.max((got - expected).abs());
            energy += (expected as f64) * (expected as f64);
        }
    }
    // Documented tolerance: absolute sample error below 1e-3 (roughly -60 dBFS).
    assert!(max_diff < 1e-3, "max sample difference {max_diff}");
    assert!(energy > 1.0, "reference is not silent");
}

#[test]
fn detects_ogg_stream() {
    assert!(is_ogg_stream(OGG));
    assert!(!is_ogg_stream(b"RIFF"));
    assert!(!is_ogg_stream(b""));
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
    fmt.extend_from_slice(&2u16.to_le_bytes()); // channels
    fmt.extend_from_slice(&22050u32.to_le_bytes());
    fmt.extend_from_slice(&88200u32.to_le_bytes());
    fmt.extend_from_slice(&4u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());

    let mut riff = Vec::new();
    riff.extend_from_slice(b"RIFF");
    let size = 4 + fmt.len() + data_chunk.len();
    riff.extend_from_slice(&(size as u32).to_le_bytes());
    riff.extend_from_slice(b"WAVE");
    riff.extend_from_slice(&fmt);
    riff.extend_from_slice(&data_chunk);
    riff
}

#[test]
fn detects_and_decodes_ogg_in_wav() {
    let wav = ogg_in_wav(0x674F);
    assert!(is_ogg_wav(&wav));
    let d = decode(&wav).expect("decodes Ogg-in-WAV");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);
}

#[test]
fn non_ogg_wav_tag_is_not_ogg_wav() {
    // The format tag says PCM, so is_ogg_wav is false. decode() still scans
    // for Ogg pages anywhere in the bytes, exactly like the C++ wrapper.
    let wav = ogg_in_wav(1);
    assert!(!is_ogg_wav(&wav));
}

#[test]
fn truncated_inputs_never_panic() {
    for cut in (0..OGG.len()).step_by(7) {
        let _ = decode(&OGG[..cut]);
    }
    // Corrupt a spread of individual bytes too.
    for pos in (0..OGG.len()).step_by(7) {
        let mut bad = OGG.to_vec();
        bad[pos] ^= 0xff;
        let _ = decode(&bad);
    }
    // Random-looking bytes and empty input.
    assert!(decode(b"").is_none());
    let garbage: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let _ = decode(&garbage);
}

#[test]
fn chained_streams_are_decoded_in_sequence() {
    let mut chained = Vec::new();
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    let d = decode(&chained).expect("decodes chain");
    assert_eq!(d.channels, 2);
    assert_eq!(d.sample_rate, 22050);
    // Two identical links, each trimmed to its granule (11025).
    assert_eq!(d.data[0].len(), 2 * 11025);
    // The second link repeats the first.
    for i in 0..11025 {
        assert!((d.data[0][i] - d.data[0][11025 + i]).abs() < 1e-6);
    }
}

const MONO: &[u8] = include_bytes!("data/mono.ogg");
const MONO_REF: &[u8] = include_bytes!("data/mono_stb.f32");

#[test]
fn mono_matches_c_decoder() {
    let d = decode(MONO).expect("decodes");
    assert_eq!(d.channels, 1);
    let reference: Vec<f32> = MONO_REF
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    assert_eq!(d.data[0].len(), reference.len());
    let n = d.data[0].len().min(reference.len());
    let mut max_diff = 0.0f32;
    for i in 0..n {
        max_diff = max_diff.max((d.data[0][i] - reference[i]).abs());
    }
    assert!(max_diff < 1e-3, "mono max sample difference {max_diff}");
}

const LONG: &[u8] = include_bytes!("data/long.ogg");

/// The granule position of the last Ogg page in `data`.
fn last_granule(data: &[u8]) -> u64 {
    let mut pos = 0;
    let mut last = 0u64;
    while let Some(i) = data[pos..].windows(4).position(|w| w == b"OggS") {
        let i = pos + i;
        if i + 27 > data.len() {
            break;
        }
        let seg = data[i + 26] as usize;
        let hdr = 27 + seg;
        if i + hdr > data.len() {
            break;
        }
        let body: usize = data[i + 27..i + hdr].iter().map(|&b| b as usize).sum();
        if i + hdr + body > data.len() {
            break;
        }
        last = u64::from_le_bytes(data[i + 6..i + 14].try_into().unwrap());
        pos = i + hdr + body;
    }
    last
}

#[test]
fn end_of_stream_length_matches_granule() {
    let d = decode(OGG).expect("decodes");
    let granule = last_granule(OGG);
    assert_eq!(granule, 11025);
    assert_eq!(d.data[0].len() as u64, granule);
    assert_eq!(d.data[1].len() as u64, granule);
}

#[test]
fn seek_point_lands_on_a_packet_boundary_before_target() {
    // Early target: start at the first audio page.
    let early = find_seek_page(LONG, 1_000).expect("seek point");
    assert_eq!(early.sample, 0);
    // Later target: bisection picks a page after the first, with a granule
    // position before the target.
    let late = find_seek_page(LONG, 50_000).expect("seek point");
    assert!(late.page_offset > early.page_offset);
    assert!(late.sample > 0 && late.sample <= 50_000);
}

#[test]
fn decode_from_matches_the_tail_of_a_full_decode() {
    let full = decode(LONG).expect("full decode");
    assert_eq!(full.channels, 1);
    for target in [0u64, 5_000, 30_000, 50_000, 66_000] {
        let tail = decode_from(LONG, target).expect("seek decode");
        let start = target as usize;
        let expected = full.data[0].len().saturating_sub(start);
        assert_eq!(tail.data[0].len(), expected, "target {target}");
        let mut max_diff = 0.0f32;
        for i in 0..expected {
            max_diff = max_diff.max((tail.data[0][i] - full.data[0][start + i]).abs());
        }
        assert!(max_diff < 1e-3, "target {target} max diff {max_diff}");
    }
}

#[test]
fn seek_across_chained_links() {
    let mut chained = Vec::new();
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    let full = decode(&chained).expect("full chain decode");
    assert_eq!(full.data[0].len(), 3 * 11025);

    // debug: compare target 0 piecewise
    let tail0 = decode_from(&chained, 0).expect("seek 0");
    for (label, range) in [("link0", 0..11025usize), ("link1", 11025..22050usize), ("link2", 22050..33075usize)] {
        let mut max_diff = 0.0f32;
        let mut max_i = 0usize;
        for i in range.clone() {
            let d = (tail0.data[0][i] - full.data[0][i]).abs();
            if d > max_diff { max_diff = d; max_i = i; }
        }
        eprintln!("{label}: max_diff={max_diff} at {max_i}");
    }

    // targets in first link, at boundary, inside second, inside third, near end
    for target in [0u64, 5_000, 11_025, 15_000, 22_050, 28_000, 33_000] {
        let tail = decode_from(&chained, target).expect("seek decode");
        let start = target as usize;
        let expected = full.data[0].len().saturating_sub(start);
        assert_eq!(tail.data[0].len(), expected, "target {target}");
        assert_eq!(tail.data[1].len(), expected, "target {target} ch1");
        let mut max_diff = 0.0f32;
        let mut max_i = 0usize;
        let mut max_c = 0usize;
        for i in 0..expected {
            for c in 0..2 {
                let d = (tail.data[c][i] - full.data[c][start + i]).abs();
                if d > max_diff { max_diff = d; max_i = i; max_c = c; }
            }
        }
        assert!(max_diff < 1e-3, "target {target} max diff {max_diff} at i={max_i} c={max_c} (got {} expected {})", tail.data[max_c].get(max_i).copied().unwrap_or(f32::NAN), full.data[max_c].get(start+max_i).copied().unwrap_or(f32::NAN));
    }
}

#[test]
fn find_seek_page_across_chained_links() {
    let mut chained = Vec::new();
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    let first_link_page = find_seek_page(OGG, 5_000).expect("single");
    let p0 = find_seek_page(&chained, 5_000).expect("chain first link");
    let p1 = find_seek_page(&chained, 15_000).expect("chain second link");
    // first-link target behaves like the single stream
    assert_eq!(p0.page_offset, first_link_page.page_offset);
    assert_eq!(p0.sample, first_link_page.sample);
    // second-link target must point into the second link (past first link's bytes)
    assert!(p1.page_offset >= OGG.len() - 64); // allow small alignment slack
    assert!(p1.sample <= 15_000 - 11_025);
}

#[test]
fn cpp_minimal_wav_header_and_all_ogg_tags() {
    // From tests/tests.cpp (ogg_vorbis_decodes_like_fl): minimal 22-byte RIFF/WAVE header.
    let wav_header: [u8; 22] = [
        b'R', b'I', b'F', b'F', 30, 0, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ', 2, 0,
        0, 0, 0x4F, 0x67,
    ];
    assert!(is_ogg_wav(&wav_header));
    assert!(!is_ogg_stream(&wav_header));
    assert!(decode(&wav_header).is_none());

    for tag in [0x674Fu16, 0x6750u16, 0x6751u16] {
        let wav = ogg_in_wav(tag);
        assert!(is_ogg_wav(&wav), "tag {tag:#x} should be recognized");
    }
}

#[test]
fn decoded_vectors_keep_no_excess_spare_capacity() {
    // From tests/Perf190pxTests.inc: capacity - len <= 16384 after decode.
    for input in [OGG, MONO, LONG] {
        let d = decode(input).expect("decodes");
        for v in &d.data {
            assert!(
                v.capacity() - v.len() <= 16384,
                "excess slack: cap={} len={}",
                v.capacity(),
                v.len()
            );
        }
    }
    let mut chained = Vec::new();
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    chained.extend_from_slice(OGG);
    let d = decode(&chained).expect("decodes chained");
    for v in &d.data {
        assert!(
            v.capacity() - v.len() <= 16384,
            "chained excess slack: cap={} len={}",
            v.capacity(),
            v.len()
        );
    }
}

#[test]
fn is_ogg_wav_edge_cases() {
    assert!(!is_ogg_wav(b""));
    assert!(!is_ogg_wav(b"RIFF\x00\x00\x00\x00WAV"));
    assert!(!is_ogg_wav(b"NOPE\x00\x00\x00\x00WAVEfmt \x02\x00\x00\x00\x4F\x67"));
    // Truncated fmt chunk (missing second byte of format tag).
    assert!(!is_ogg_wav(b"RIFF\x15\x00\x00\x00WAVEfmt \x02\x00\x00\x00\x4F"));

    // Odd-sized JUNK chunk (3 bytes + 1 padding byte) before fmt chunk with tag 0x6750.
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&26u32.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"JUNK");
    wav.extend_from_slice(&3u32.to_le_bytes());
    wav.extend_from_slice(&[1, 2, 3, 0]); // 3 bytes + 1 pad byte
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&2u32.to_le_bytes());
    wav.extend_from_slice(&0x6750u16.to_le_bytes());
    assert!(is_ogg_wav(&wav));
}

#[test]
fn chained_link_channel_mismatch_stops_decoding() {
    // Stereo OGG followed by MONO: decoder must stop at the channel change.
    let mut mixed = Vec::new();
    mixed.extend_from_slice(OGG);
    mixed.extend_from_slice(MONO);
    let d = decode(&mixed).expect("decodes first link");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);
    assert_eq!(d.data[1].len(), 11025);
}

#[test]
fn trailing_non_vorbis_bytes_after_eos_keeps_first_link() {
    let mut with_tail = Vec::new();
    with_tail.extend_from_slice(OGG);
    with_tail.extend_from_slice(b"OggS\x00\x02garbage_not_a_valid_page");
    let d = decode(&with_tail).expect("decodes first link");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);
}

#[test]
fn seek_edge_cases_empty_garbage_and_past_end() {
    assert!(find_seek_page(b"", 0).is_none());
    assert!(decode_from(b"", 0).is_none());
    let garbage: Vec<u8> = (0..512u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    assert!(find_seek_page(&garbage, 0).is_none());
    assert!(decode_from(&garbage, 0).is_none());

    let past = decode_from(OGG, 100_000).expect("past-end seek returns empty");
    assert_eq!(past.channels, 2);
    assert_eq!(past.data[0].len(), 0);
    assert_eq!(past.data[1].len(), 0);

    let max_t = decode_from(OGG, u64::MAX).expect("u64::MAX seek does not overflow");
    assert_eq!(max_t.channels, 2);
    assert_eq!(max_t.data[0].len(), 0);
}

#[test]
fn decode_from_chained_mismatch_keeps_earlier_link() {
    // Stereo OGG followed by MONO: seeking inside the first link must keep
    // the first link's tail and stop at the channel-mismatched second link.
    let mut mixed = Vec::new();
    mixed.extend_from_slice(OGG);
    mixed.extend_from_slice(MONO);
    let d = decode_from(&mixed, 5_000).expect("keeps first link");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025 - 5_000);
    assert_eq!(d.data[1].len(), 11025 - 5_000);
}

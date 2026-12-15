//! End-to-end decoding tests against a short Ogg Vorbis fixture.
//!
//! `tone.ogg` is a 0.5 s stereo 22050 Hz sine mix encoded with libvorbis;
//! `tone_stb.f32` is the interleaved f32 reference produced by the C
//! stb_vorbis decoder from `third_party/stb_vorbis`. Both decoders implement
//! the Vorbis specification, so the PCM is compared with a tolerance (the
//! Rust port uses the reference MDCT rather than stb's hand-unrolled one).

use lynx_codecs_b::{
    PushDecoder, PushInfo, StbError, comment, convert_short_interleaved, decode, decode_from,
    decode_memory_short, find_seek_page, float_to_short, is_ogg_stream, is_ogg_wav,
};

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

const FLOOR0: &[u8] = include_bytes!("data/floor0.ogg");
const FLOOR0_LV: &[u8] = include_bytes!("data/floor0_lv.f32");
const LONG_REF: &[u8] = include_bytes!("data/long_stb.f32");

fn f32_reference(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

#[test]
fn floor0_matches_the_libvorbis_reference() {
    // floor0.ogg exercises floor 0, which stb_vorbis does not implement; the
    // reference comes from the app's libvorbis decoder.
    let d = decode(FLOOR0).expect("decodes floor 0");
    assert_eq!(d.channels, 1);
    assert_eq!(d.sample_rate, 22050);
    let reference = f32_reference(FLOOR0_LV);
    assert_eq!(d.data[0].len(), reference.len());
    let mut max_diff = 0.0f32;
    for (got, expected) in d.data[0].iter().zip(&reference) {
        max_diff = max_diff.max((got - expected).abs());
    }
    assert!(max_diff < 1e-3, "floor 0 max sample difference {max_diff}");
}

// ---------------------------------------------------------------------------
// Malformed / chained stream handling
// ---------------------------------------------------------------------------

/// Byte ranges `(offset, length)` of the Ogg pages in `data`.
fn page_ranges(data: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = data[pos..].windows(4).position(|w| w == b"OggS").map(|i| pos + i) {
        if i + 27 > data.len() {
            break;
        }
        let header = 27 + data[i + 26] as usize;
        if i + header > data.len() {
            break;
        }
        let body: usize = data[i + 27..i + header].iter().map(|&b| b as usize).sum();
        if i + header + body > data.len() {
            break;
        }
        out.push((i, header + body));
        pos = i + header + body;
    }
    out
}

/// Ogg CRC32: poly 0x04c11db7, init 0, no reflection, no final xor.
fn ogg_crc(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn set_page_crc(page: &mut [u8]) {
    page[22..26].fill(0);
    let crc = ogg_crc(page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
}

/// The packets that end on `page`, in order (a trailing partial is dropped).
fn page_packets(page: &[u8]) -> Vec<Vec<u8>> {
    let segments = page[26] as usize;
    let body = &page[27 + segments..];
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut end = 0usize;
    for &l in &page[27..27 + segments] {
        end += l as usize;
        if l < 255 {
            out.push(body[start..end].to_vec());
            start = end;
        }
    }
    out
}

fn lacing_for(body_len: usize) -> Vec<u8> {
    let mut v = vec![255u8; body_len / 255];
    v.push((body_len % 255) as u8);
    v
}

/// Rebuilds a page from `template`'s fixed header with new values.
fn build_page(template: &[u8], seq: u32, flags: u8, lacing: &[u8], body: &[u8]) -> Vec<u8> {
    let mut page = template[..27].to_vec();
    page[5] = flags;
    page[18..22].copy_from_slice(&seq.to_le_bytes());
    page[26] = lacing.len() as u8;
    page.extend_from_slice(lacing);
    page.extend_from_slice(body);
    set_page_crc(&mut page);
    page
}

#[test]
fn headers_only_stream_decodes_with_no_samples() {
    let (audio_page, _) = page_ranges(OGG)[2];
    let d = decode(&OGG[..audio_page]).expect("headers decode");
    assert_eq!(d.channels, 2);
    assert_eq!(d.sample_rate, 22050);
    assert_eq!(d.data[0].len(), 0);
    assert_eq!(d.data[1].len(), 0);
}

#[test]
fn truncated_page_keeps_the_decoded_prefix() {
    let ranges = page_ranges(OGG);
    // Cut inside the audio page: the headers are complete, no audio page is.
    let d = decode(&OGG[..ranges[2].0 + 10]).expect("headers survive");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 0);
    // Cut inside the setup header page: no stream opens.
    assert!(decode(&OGG[..ranges[1].0 + 10]).is_none());
}

#[test]
fn bad_crc_on_an_audio_page_drops_its_samples() {
    let ranges = page_ranges(OGG);
    let (start, _) = ranges[2];
    let mut bad = OGG.to_vec();
    bad[start + 22] ^= 0xff;
    let d = decode(&bad).expect("headers survive");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 0);
}

#[test]
fn bad_crc_mid_stream_keeps_earlier_audio() {
    let full = decode(LONG).expect("full decode");
    let ranges = page_ranges(LONG);
    let (start, _) = ranges[ranges.len() / 2];
    let mut bad = LONG.to_vec();
    bad[start + 22] ^= 0xff;
    let d = decode(&bad).expect("prefix survives");
    assert_eq!(d.channels, 1);
    assert!(!d.data[0].is_empty());
    assert!(d.data[0].len() < full.data[0].len());
}

#[test]
fn eos_page_ends_the_stream_early() {
    let ranges = page_ranges(LONG);
    let (start, len) = ranges[ranges.len() / 2];
    let mut page = LONG[start..start + len].to_vec();
    let granule = u64::from_le_bytes(page[6..14].try_into().unwrap());
    page[5] |= 4; // EOS
    set_page_crc(&mut page);
    let mut data = LONG[..start].to_vec();
    data.extend_from_slice(&page);
    data.extend_from_slice(&LONG[start + len..]);
    let d = decode(&data).expect("decodes up to EOS");
    assert_eq!(d.channels, 1);
    assert_eq!(d.data[0].len() as u64, granule);
}

#[test]
fn cleared_eos_still_decodes_the_audio() {
    let ranges = page_ranges(OGG);
    let (start, len) = ranges[2];
    let mut page = OGG[start..start + len].to_vec();
    page[5] &= !4; // clear EOS
    set_page_crc(&mut page);
    let mut data = OGG[..start].to_vec();
    data.extend_from_slice(&page);
    let d = decode(&data).expect("decodes without EOS");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);
}

#[test]
fn zero_and_16_channel_id_headers_are_rejected() {
    let ranges = page_ranges(OGG);
    let (start, len) = ranges[0];
    let body = 27 + OGG[start + 26] as usize;
    for channels in [0u8, 16] {
        let mut data = OGG.to_vec();
        data[start + body + 11] = channels;
        let mut page = data[start..start + len].to_vec();
        set_page_crc(&mut page);
        data[start..start + len].copy_from_slice(&page);
        assert!(decode(&data).is_none(), "channels {channels}");
    }
}

#[test]
fn chained_link_truncated_in_the_second_link_keeps_the_first() {
    let mut data = OGG.to_vec();
    data.extend_from_slice(&OGG[..100]);
    let d = decode(&data).expect("first link survives");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);
}

#[test]
fn hole_between_header_pages_aborts_the_link() {
    let ranges = page_ranges(OGG);
    let first = &OGG[ranges[0].0..ranges[0].0 + ranges[0].1];
    let second = &OGG[ranges[1].0..ranges[1].0 + ranges[1].1];
    let audio = &OGG[ranges[2].0..ranges[2].0 + ranges[2].1];

    let packets = page_packets(second);
    assert_eq!(packets.len(), 2, "comment + setup");
    let comment = build_page(second, 1, 0, &lacing_for(packets[0].len()), &packets[0]);
    let setup = build_page(second, 2, 0, &lacing_for(packets[1].len()), &packets[1]);

    let renumber = |seq: u32| {
        let mut p = audio.to_vec();
        p[18..22].copy_from_slice(&seq.to_le_bytes());
        set_page_crc(&mut p);
        p
    };

    // Sanity: comment and setup split over two pages still decode.
    let mut ok = first.to_vec();
    ok.extend_from_slice(&comment);
    ok.extend_from_slice(&setup);
    ok.extend_from_slice(&renumber(3));
    let d = decode(&ok).expect("split headers decode");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 11025);

    // Drop the comment page: the setup page now follows a hole. The wrapper
    // aborts the link (`ogg_stream_packetout` returns -1 for the gap).
    let mut hole = first.to_vec();
    hole.extend_from_slice(&setup);
    hole.extend_from_slice(&renumber(4));
    assert!(decode(&hole).is_none());
}

/// The Ogg pages of `data`, each as its own byte vector.
fn pages(data: &[u8]) -> Vec<Vec<u8>> {
    page_ranges(data)
        .into_iter()
        .map(|(offset, len)| data[offset..offset + len].to_vec())
        .collect()
}

fn assemble(pages: &[Vec<u8>]) -> Vec<u8> {
    pages.iter().flatten().copied().collect()
}

// The expected lengths below are the C++ oracle's (`oggdecode`, libvorbis):
// the wrapper appends libvorbis' raw output, so holes and out-of-order pages
// keep decoding with libvorbis' own granule bookkeeping.

#[test]
fn bad_crc_mid_stream_matches_libvorbis_length() {
    let mut ps = pages(LONG);
    ps[2][22] ^= 0xff; // stored CRC of an audio page
    let d = decode(&assemble(&ps)).expect("prefix and suffix decode");
    assert_eq!(d.data[0].len(), 43_750);
}

#[test]
fn missing_eos_page_matches_libvorbis_length() {
    let mut ps = pages(LONG);
    let last = ps.len() - 1;
    ps[last][5] &= !4;
    set_page_crc(&mut ps[last]);
    let d = decode(&assemble(&ps)).expect("decodes without EOS");
    assert_eq!(d.data[0].len(), 66_432);
}

#[test]
fn duplicate_page_matches_libvorbis_length() {
    let mut ps = pages(LONG);
    let copy = ps[2].clone();
    ps.insert(2, copy);
    let d = decode(&assemble(&ps)).expect("decodes with a duplicate page");
    assert_eq!(d.data[0].len(), 88_422);
}

#[test]
fn swapped_pages_match_libvorbis_length() {
    let mut ps = pages(LONG);
    ps.swap(2, 3);
    let d = decode(&assemble(&ps)).expect("decodes out-of-order pages");
    assert_eq!(d.data[0].len(), 66_304);
}

#[test]
fn same_serial_chain_without_eos_matches_libvorbis_length() {
    let mut ps = pages(OGG);
    let last = ps.len() - 1;
    ps[last][5] &= !4;
    set_page_crc(&mut ps[last]);
    ps.extend(pages(OGG));
    let d = decode(&assemble(&ps)).expect("decodes both links");
    assert_eq!(d.channels, 2);
    assert_eq!(d.data[0].len(), 22_434);
}

#[test]
fn long_matches_c_decoder() {
    let d = decode(LONG).expect("decodes");
    assert_eq!(d.channels, 1);
    let reference = f32_reference(LONG_REF);
    assert_eq!(d.data[0].len(), reference.len());
    let mut max_diff = 0.0f32;
    for (got, expected) in d.data[0].iter().zip(&reference) {
        max_diff = max_diff.max((got - expected).abs());
    }
    assert!(max_diff < 1e-3, "long max sample difference {max_diff}");
}

#[test]
fn comment_header_is_kept_and_queryable() {
    // Fixtures carry ffmpeg's vendor/tag (checked against the raw packets);
    // libvorbis returns them via vorbis_comment_query, case-insensitively.
    let c = comment(OGG).expect("comment header");
    assert_eq!(c.vendor, b"Lavf61.1.100");
    assert_eq!(c.query(b"ENCODER", 0), Some(b"Lavc61.3.100 libvorbis".as_slice()));
    assert_eq!(c.query_count(b"encoder"), 1);
    assert_eq!(c.query(b"encoder", 1), None);
    assert_eq!(c.query(b"vendor", 0), None);

    let d = decode(OGG).expect("decodes");
    assert_eq!(d.comment, c);

    let seeked = decode_from(OGG, 100).expect("seek-decodes");
    assert_eq!(seeked.comment.vendor, b"Lavf61.1.100");

    // floor0.ogg has an empty vendor and no comments, but still a header.
    let empty = comment(include_bytes!("data/floor0.ogg")).expect("comment header");
    assert!(empty.vendor.is_empty() && empty.comments.is_empty());

    assert_eq!(comment(b""), None);
    assert_eq!(comment(b"RIFF....WAVE"), None);
    assert_eq!(comment(&OGG[..40]), None); // truncated before comment packet ends
}

#[test]
fn id_header_bitrates_are_exposed_on_decoded() {
    // Packet bytes 16..28 of each fixture's id header, read as libvorbis
    // signed LE upper/nominal/lower (verified against the raw packets).
    let d = decode(OGG).expect("decodes");
    assert_eq!((d.bitrate_upper, d.bitrate_nominal, d.bitrate_lower), (0, 77_333, 0));

    let m = decode(MONO).expect("decodes");
    assert_eq!((m.bitrate_upper, m.bitrate_nominal, m.bitrate_lower), (0, 45_111, 0));

    let f = decode(FLOOR0).expect("decodes");
    assert_eq!((f.bitrate_upper, f.bitrate_nominal, f.bitrate_lower), (0, 0, 0));

    // Same values via Ogg-in-WAV and via a seeked decode.
    let w = decode(&ogg_in_wav(0x6750)).expect("decodes");
    assert_eq!(w.bitrate_nominal, 77_333);
    let s = decode_from(OGG, 100).expect("seek-decodes");
    assert_eq!((s.bitrate_upper, s.bitrate_nominal, s.bitrate_lower), (0, 77_333, 0));

    // Chained mono link (channel mismatch stops it) must not overwrite the
    // first link's fields, like sample_rate/channels.
    let mut ps = pages(OGG);
    ps.extend(pages(MONO));
    let c = decode(&assemble(&ps)).expect("decodes first link");
    assert_eq!(c.bitrate_nominal, 77_333);
}

fn push_decode(bytes: &[u8], chunk: usize) -> (Vec<Vec<f32>>, usize, Option<PushInfo>) {
    let mut dec = PushDecoder::new();
    let mut consumed_total = 0usize;
    let mut data: Vec<Vec<f32>> = Vec::new();
    let mut off = 0usize;
    while off < bytes.len() {
        let n = chunk.min(bytes.len() - off);
        dec.push(&bytes[off..off + n]);
        off += n;
        loop {
            let (c, frame) = dec.decode_frame();
            consumed_total += c;
            match frame {
                Some(f) => {
                    if data.is_empty() && f.channels() > 0 {
                        data = vec![Vec::new(); f.channels()];
                    }
                    for (ch, src) in f.data.iter().enumerate() {
                        data[ch].extend_from_slice(src);
                    }
                }
                None => break,
            }
        }
    }
    dec.finish();
    loop {
        let (c, frame) = dec.decode_frame();
        consumed_total += c;
        match frame {
            Some(f) => {
                if data.is_empty() && f.channels() > 0 {
                    data = vec![Vec::new(); f.channels()];
                }
                for (ch, src) in f.data.iter().enumerate() {
                    data[ch].extend_from_slice(src);
                }
            }
            None => break,
        }
    }
    (data, consumed_total, dec.info().cloned())
}

#[test]
fn pushdata_matches_whole_buffer_decode_at_any_chunking() {
    let whole = decode(OGG).expect("decodes");
    for chunk in [1usize, 3, 7, 64, 4096, usize::MAX] {
        let (data, consumed, info) = push_decode(OGG, chunk);
        assert_eq!(data, whole.data, "chunk {chunk}");
        assert_eq!(consumed, OGG.len(), "chunk {chunk} consumed");
        let info = info.expect("info");
        assert_eq!(info.sample_rate, 22050);
        assert_eq!(info.channels, 2);
        assert_eq!(info.bitrate_nominal, 77_333);
        assert_eq!(info.comment.vendor, b"Lavf61.1.100");
    }
    for bytes in [MONO, LONG, FLOOR0] {
        let whole = decode(bytes).expect("decodes");
        let (data, consumed, _) = push_decode(bytes, 7);
        assert_eq!(data, whole.data);
        assert_eq!(consumed, bytes.len());
    }
    // Chained link with mismatched channels: pushdata stops like decode.
    let mut ps = pages(OGG);
    ps.extend(pages(MONO));
    let chained = assemble(&ps);
    assert_eq!(push_decode(&chained, 13).0, decode(&chained).expect("decodes").data);
}

#[test]
fn pushdata_partial_input_waits_for_more() {
    let mut dec = PushDecoder::new();
    dec.push(&OGG[..40]);
    let (consumed, frame) = dec.decode_frame();
    assert!(frame.is_none());
    assert!(consumed <= 40);
    assert!(dec.info().is_none());
    dec.push(&OGG[40..]);
    dec.finish();
    let frames = dec.drain_frames();
    assert!(frames.iter().any(|f| f.samples() > 0));
    assert!(frames.iter().all(|f| f.data.iter().all(|c| c.iter().all(|s| s.is_finite()))));
}

#[test]
fn pushdata_flush_resyncs_and_first_frame_is_empty() {
    // stb flush drops state; the next decoded packet yields 0 samples.
    let mut dec = PushDecoder::new();
    dec.flush();
    dec.push(OGG);
    dec.finish();
    // Flush before headers: still a full decode.
    let mut data: Vec<Vec<f32>> = Vec::new();
    for f in dec.drain_frames() {
        if data.is_empty() && f.channels() > 0 {
            data = vec![Vec::new(); f.channels()];
        }
        for (c, ch) in f.data.iter().enumerate() {
            data[c].extend_from_slice(ch);
        }
    }
    assert_eq!(data, decode(OGG).expect("decodes").data);

    // Flush mid-stream, then feed the remainder (mid-page): setup is kept,
    // resync lands on the next packet, whose frame is empty.
    let half = LONG.len() / 2;
    let mut dec = PushDecoder::new();
    dec.push(&LONG[..half]);
    let _ = dec.drain_frames();
    dec.flush();
    dec.push(&LONG[half..]);
    dec.finish();
    let frames = dec.drain_frames();
    assert!(!frames.is_empty());
    assert_eq!(frames[0].samples(), 0, "first frame after flush");
    assert!(frames.iter().skip(1).any(|f| f.samples() > 0));
    assert!(frames.iter().all(|f| f.data.iter().all(|c| c.iter().all(|s| s.is_finite()))));
}

#[test]
fn short_surfaces_match_float_decode() {
    let whole = decode(OGG).expect("decodes");
    let (channels, shorts) = decode_memory_short(OGG).expect("shorts");
    assert_eq!(channels, 2);
    assert_eq!(shorts.len(), whole.data[0].len() * 2);
    assert_eq!(shorts, convert_short_interleaved(&whole.data, 2));

    // Mono coercion through the samples-spanning reader: channels summed
    // in f32 first, then converted (stb compute_samples order).
    let mut dec = PushDecoder::new();
    dec.push(OGG);
    dec.finish();
    let mut mono = Vec::new();
    loop {
        let part = dec.read_samples_short_interleaved(1, 333);
        if part.is_empty() {
            break;
        }
        mono.extend_from_slice(&part);
    }
    let expected: Vec<i16> = whole.data[0]
        .iter()
        .zip(&whole.data[1])
        .map(|(&l, &r)| float_to_short(l + r))
        .collect();
    assert_eq!(mono, expected);

    // Spanning reads at native channels equal decode_memory_short.
    let mut dec = PushDecoder::new();
    dec.push(MONO);
    dec.finish();
    let mut spanned = Vec::new();
    loop {
        let part = dec.read_samples_short_interleaved(1, 100);
        if part.is_empty() {
            break;
        }
        spanned.extend_from_slice(&part);
    }
    assert_eq!(spanned, decode_memory_short(MONO).expect("shorts").1);

    // Per-frame planar shorts.
    let mut dec = PushDecoder::new();
    dec.push(OGG);
    dec.finish();
    let (c, planar) = dec.decode_frame_short(2);
    let _ = c;
    assert!(planar.is_some()); // first (empty) frame converts to empty channels
}

#[test]
fn pushdata_garbage_never_panics() {
    let mut dec = PushDecoder::new();
    let mut state = 0x2545_u32;
    for _ in 0..64 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let buf = [state as u8, (state >> 8) as u8, (state >> 16) as u8, (state >> 24) as u8];
        dec.push(&buf);
        let _ = dec.decode_frame();
    }
    dec.finish();
    let _ = dec.drain_frames();
    assert!(dec.is_done());
}

#[test]
fn pull_open_memory_matches_decode_and_info() {
    use lynx_codecs_b::PullDecoder;
    let whole = decode(OGG).expect("decodes");
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    assert_eq!(p.info().sample_rate, 22050);
    assert_eq!(p.info().channels, 2);
    assert_eq!(p.info().bitrate_nominal, 77_333);
    assert_eq!(p.comment().vendor, b"Lavf61.1.100");
    assert_eq!(p.comment().query(b"encoder", 0), Some(b"Lavc61.3.100 libvorbis".as_slice()));
    assert_eq!(p.stream_length_in_samples(), 11_025);
    assert!((p.stream_length_in_seconds() - 0.5).abs() < 1e-6);
    assert_eq!(p.sample_offset(), 0);

    // Frame-by-frame concat == whole-buffer decode; first frame is the
    // first real packet output (the pumped empty frame is gone).
    let first = p.get_frame_float().expect("frame");
    assert!(first.samples() > 0);
    assert_eq!(p.sample_offset(), first.samples() as u64);
    let mut data = first.data;
    while let Some(f) = p.get_frame_float() {
        for (c, ch) in f.data.iter().enumerate() {
            data[c].extend_from_slice(ch);
        }
    }
    assert_eq!(data, whole.data);
    assert!(p.at_end());
    assert_eq!(p.sample_offset(), 11_025);
    assert_eq!(p.get_samples_float(2, 10)[0].len(), 0);

    assert!(PullDecoder::open_memory(b"").is_none());
    assert!(PullDecoder::open_memory(b"RIFF....WAVE").is_none());
    assert!(PullDecoder::open_memory(&OGG[..40]).is_none());
}

#[test]
fn pull_samples_reads_span_frames_with_stb_float_rules() {
    use lynx_codecs_b::PullDecoder;
    let whole = decode(OGG).expect("decodes");

    // Interleaved float, chunked requests spanning frames.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let mut inter = Vec::new();
    loop {
        let part = p.get_samples_float_interleaved(2, 1000);
        if part.is_empty() {
            break;
        }
        inter.extend_from_slice(&part);
    }
    let expected: Vec<f32> = (0..whole.data[0].len())
        .flat_map(|i| [whole.data[0][i], whole.data[1][i]])
        .collect();
    assert_eq!(inter, expected);

    // Float samples do NOT coerce: 1 requested channel = channel 0 only.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let ch0 = p.get_samples_float(1, 500);
    assert_eq!(ch0, vec![whole.data[0][..500].to_vec()]);
    // Extra requested channels are zero-filled.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let four = p.get_samples_float(4, 200);
    assert_eq!(four[0], whole.data[0][..200].to_vec());
    assert_eq!(four[1], whole.data[1][..200].to_vec());
    assert!(four[2].iter().all(|s| *s == 0.0) && four[3].iter().all(|s| *s == 0.0));
    assert!(p.get_samples_float(0, 10).is_empty());
}

#[test]
fn pull_short_reads_coerce_and_truncate_like_stb() {
    use lynx_codecs_b::PullDecoder;
    let whole = decode(OGG).expect("decodes");

    // Spanning interleaved shorts at native channels == converted decode.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let mut shorts = Vec::new();
    loop {
        let part = p.get_samples_short_interleaved(2, 666);
        if part.is_empty() {
            break;
        }
        shorts.extend_from_slice(&part);
    }
    assert_eq!(shorts, convert_short_interleaved(&whole.data, 2));

    // Mono samples read sums both channels (stb coercion), unlike float.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let mono = p.get_samples_short_interleaved(1, 400);
    let expected: Vec<i16> = whole.data[0][..400]
        .iter()
        .zip(&whole.data[1])
        .map(|(&l, &r)| float_to_short(l + r))
        .collect();
    assert_eq!(mono, expected);

    // Frame shorts: truncation discards the frame remainder.
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    let full = p.get_frame_short_interleaved(2, usize::MAX);
    let mut p2 = PullDecoder::open_memory(OGG).expect("opens");
    assert!(p2.seek(0));
    let trunc = p2.get_frame_short_interleaved(2, 4);
    assert_eq!(trunc.len(), 4);
    assert_eq!(trunc, full[..4].to_vec());
    // after a truncated frame read, the next frame starts at the next packet
    let next = p2.get_frame_short(2, usize::MAX);
    assert!(next.iter().all(|c| !c.is_empty()));
}

#[test]
fn pull_seek_frame_and_seek_match_decode_offsets() {
    use lynx_codecs_b::PullDecoder;
    let whole = decode(LONG).expect("decodes");
    let total = whole.data[0].len() as u64;

    // Record frame starts/lengths from a first pass.
    let mut p = PullDecoder::open_memory(LONG).expect("opens");
    let mut starts = Vec::new();
    let mut frames = Vec::new();
    let mut at = 0u64;
    while let Some(f) = p.get_frame_float() {
        starts.push(at);
        at += f.samples() as u64;
        frames.push(f);
    }
    assert_eq!(at, total);

    // seek_frame(mid-frame sample): next frame is the containing frame.
    let target = 40_000u64;
    let i = starts.partition_point(|&s| s <= target) - 1;
    let mut p = PullDecoder::open_memory(LONG).expect("opens");
    assert!(p.seek_frame(target));
    assert_eq!(p.sample_offset(), starts[i]);
    assert_eq!(p.get_frame_float().expect("frame").data, frames[i].data);

    // seek: exact sample.
    let mut p = PullDecoder::open_memory(LONG).expect("opens");
    assert!(p.seek(12_345));
    assert_eq!(p.sample_offset(), 12_345);
    let tail = p.get_samples_float(1, 100);
    assert_eq!(tail, vec![whole.data[0][12_345..12_445].to_vec()]);
    assert_eq!(p.sample_offset(), 12_445);

    // Seek past end: false with the cursor untouched (stb returns
    // VORBIS_seek_invalid before moving); seek(length) succeeds at
    // end, and seek_frame(length) lands on the last frame.
    assert!(!p.seek(total + 1));
    assert!(!p.at_end());
    assert_eq!(p.sample_offset(), 12_445);
    assert!(p.seek(total));
    assert!(p.at_end());
    assert!(p.seek_frame(total));
    assert_eq!(p.sample_offset(), *starts.last().unwrap());

    // seek_start rewinds.
    assert!(p.seek_start());
    let head = p.get_samples_float(1, 50);
    assert_eq!(head, vec![whole.data[0][..50].to_vec()]);
}

#[test]
fn pull_open_section_bounds_the_stream() {
    use lynx_codecs_b::PullDecoder;
    let whole = decode(OGG).expect("decodes");

    let mut buf = vec![0xABu8; 100];
    buf.extend_from_slice(OGG);
    buf.extend_from_slice(&[0xCDu8; 37]);

    let mut p = PullDecoder::open_section(&buf, 100, OGG.len()).expect("opens");
    assert_eq!(p.stream_length_in_samples(), 11_025);
    assert_eq!(p.get_samples_float(2, usize::MAX), whole.data);

    // Section clamped at buffer end; section-relative seek.
    let mut p = PullDecoder::open_section(&buf, 100, usize::MAX).expect("opens");
    assert!(p.seek(100));
    assert_eq!(p.get_samples_float(1, 10), vec![whole.data[0][100..110].to_vec()]);

    assert!(PullDecoder::open_section(&buf, buf.len(), 10).is_none());
    assert!(PullDecoder::open_section(&buf, 0, 0).is_none());
    assert!(PullDecoder::open_section(&buf, 100, 40).is_none());
}

#[test]
fn pull_is_first_link_only_unlike_chained_decode() {
    use lynx_codecs_b::PullDecoder;
    // tone+tone chained: decode() gives both links (counted in the
    // same-serial chain test), pull stops at the first link's EOS.
    let mut ps = pages(OGG);
    ps.extend(pages(OGG));
    let chained = assemble(&ps);
    let whole = decode(&chained).expect("decodes chained");
    let mut p = PullDecoder::open_memory(&chained).expect("opens");
    assert_eq!(p.stream_length_in_samples(), 11_025);
    assert_eq!(p.get_samples_float(2, usize::MAX), decode(OGG).expect("decodes").data);
    assert!(whole.data[0].len() > 11_025);
}

/// stb `stb_vorbis_get_info`: `max_frame_size = blocksize_1 >> 1`, read
/// straight out of each fixture's id-header blocksize byte (packet byte
/// 28: low nibble log2(blocksize0), high nibble log2(blocksize1)).
fn fixture_max_frame_size(bytes: &[u8]) -> usize {
    let at = bytes
        .windows(7)
        .position(|w| w == b"\x01vorbis")
        .expect("id header");
    let x = bytes[at + 28];
    (1usize << (x >> 4)) >> 1
}

#[test]
fn info_max_frame_size_matches_stb_get_info() {
    use lynx_codecs_b::PullDecoder;
    for bytes in [OGG, MONO, LONG, FLOOR0] {
        let want = fixture_max_frame_size(bytes);
        assert_eq!(want, 512);
        let mut dec = PushDecoder::new();
        dec.push(bytes);
        dec.finish();
        let _ = dec.drain_frames();
        assert_eq!(dec.info().expect("info").max_frame_size, want);
        let pull = PullDecoder::open_memory(bytes).expect("opens");
        assert_eq!(pull.info().max_frame_size, want);
    }
    // Before any header parses, push mode has no info (and no offset).
    let dec = PushDecoder::new();
    assert!(dec.info().is_none());
    assert_eq!(dec.sample_offset(), None);
}

#[test]
fn push_sample_offset_tracks_delivered_samples() {
    // stb_vorbis_get_sample_offset: invalid until the first audio frame,
    // then the position of the next sample to be delivered.
    let mut dec = PushDecoder::new();
    dec.push(OGG);
    dec.finish();
    assert_eq!(dec.sample_offset(), None);
    let mut delivered = 0u64;
    let mut first = true;
    loop {
        let (_, frame) = dec.decode_frame();
        let Some(f) = frame else { break };
        if first {
            first = false;
            assert_eq!(f.samples(), 0, "first pushdata frame is empty");
            assert_eq!(dec.sample_offset(), Some(0));
        }
        delivered += f.samples() as u64;
        assert_eq!(dec.sample_offset(), Some(delivered as i64));
    }
    let whole = decode(OGG).expect("decodes");
    assert_eq!(delivered, whole.data[0].len() as u64);
    assert_eq!(dec.sample_offset(), Some(11_025));
}

#[test]
fn push_sample_offset_is_invalid_after_flush_until_resync() {
    // Split on a page boundary (id / comment+setup / first audio page)
    // so the first push holds complete pages with real audio frames.
    let ps = pages(LONG);
    assert!(ps.len() > 3);
    let head = assemble(&ps[..3]);
    let tail = assemble(&ps[3..]);
    let mut dec = PushDecoder::new();
    dec.push(&head);
    let mut delivered = 0u64;
    for f in dec.drain_frames() {
        delivered += f.samples() as u64;
    }
    assert!(delivered > 0);
    assert_eq!(dec.sample_offset(), Some(delivered as i64));

    dec.flush();
    assert_eq!(dec.sample_offset(), None);
    dec.push(&tail);
    dec.finish();
    let frames = dec.drain_frames();
    assert!(!frames.is_empty());
    assert_eq!(frames[0].samples(), 0, "first frame after flush");
    let after: u64 = frames.iter().map(|f| f.samples() as u64).sum();
    assert!(after > 0);
    assert_eq!(dec.sample_offset(), Some(after as i64));
}

#[test]
fn push_sample_offset_restarts_at_a_chained_link() {
    let mut ps = pages(OGG);
    ps.extend(pages(OGG));
    let mut dec = PushDecoder::new();
    dec.push(&assemble(&ps));
    dec.finish();
    let mut link_delivered = 0u64;
    let mut total = 0u64;
    loop {
        let (_, frame) = dec.decode_frame();
        let Some(f) = frame else { break };
        // The second link's setup resets the decoder's count; its first
        // (empty) frame is where the reset becomes observable.
        if f.samples() == 0 && dec.sample_offset() == Some(0) && total > 0 {
            link_delivered = 0;
        }
        link_delivered += f.samples() as u64;
        total += f.samples() as u64;
        assert_eq!(dec.sample_offset(), Some(link_delivered as i64));
    }
    assert_eq!(total, 22_050);
    assert_eq!(dec.sample_offset(), Some(11_025));
}

#[test]
fn stb_error_codes_match_c_enum() {
    // enum STBVorbisError in third_party/stb_vorbis/stb_vorbis.c.
    let cases: [(StbError, i32); 21] = [
        (StbError::NoError, 0),
        (StbError::NeedMoreData, 1),
        (StbError::InvalidApiMixing, 2),
        (StbError::OutOfMem, 3),
        (StbError::FeatureNotSupported, 4),
        (StbError::TooManyChannels, 5),
        (StbError::FileOpenFailure, 6),
        (StbError::SeekWithoutLength, 7),
        (StbError::UnexpectedEof, 10),
        (StbError::SeekInvalid, 11),
        (StbError::InvalidSetup, 20),
        (StbError::InvalidStream, 21),
        (StbError::MissingCapturePattern, 30),
        (StbError::InvalidStreamStructureVersion, 31),
        (StbError::ContinuedPacketFlagInvalid, 32),
        (StbError::IncorrectStreamSerialNumber, 33),
        (StbError::InvalidFirstPage, 34),
        (StbError::BadPacketType, 35),
        (StbError::CantFindLastPage, 36),
        (StbError::SeekFailed, 37),
        (StbError::OggSkeletonNotSupported, 38),
    ];
    for (e, code) in cases {
        assert_eq!(e.code(), code, "{e:?}");
    }
    assert_eq!(StbError::default(), StbError::NoError);
}

/// Copy of `OGG` with one byte of the id-header packet changed (CRC fixed).
fn with_id_byte(packet_offset: usize, value: u8) -> Vec<u8> {
    let (start, len) = page_ranges(OGG)[0];
    let body = 27 + OGG[start + 26] as usize;
    let mut data = OGG.to_vec();
    data[start + body + packet_offset] = value;
    let mut page = data[start..start + len].to_vec();
    set_page_crc(&mut page);
    data[start..start + len].copy_from_slice(&page);
    data
}

#[test]
fn pull_try_open_reports_stb_header_errors() {
    use lynx_codecs_b::PullDecoder;
    let err = |bytes: &[u8]| match PullDecoder::try_open_memory(bytes) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    assert_eq!(err(b""), StbError::UnexpectedEof);
    assert_eq!(err(&OGG[..40]), StbError::UnexpectedEof);
    assert_eq!(err(b"RIFF....WAVE"), StbError::UnexpectedEof);
    // stb start_decoder id-packet failures.
    assert_eq!(err(&with_id_byte(11, 0)), StbError::InvalidFirstPage); // channels = 0
    assert_eq!(err(&with_id_byte(11, 17)), StbError::TooManyChannels); // > STB_VORBIS_MAX_CHANNELS
    assert_eq!(err(&with_id_byte(28, 0)), StbError::InvalidSetup); // blocksize logs 0/0
    assert_eq!(err(&with_id_byte(29, 0)), StbError::InvalidFirstPage); // framing bit clear
    assert_eq!(err(&with_id_byte(0, 2)), StbError::InvalidFirstPage); // packet type != 1
}

#[test]
fn skeleton_first_packet_reports_stb_skeleton_error() {
    use lynx_codecs_b::PullDecoder;
    // stb start_decoder: a 64-byte first packet starting "fishead\0"
    // is an Ogg skeleton stream -> VORBIS_ogg_skeleton_not_supported
    // (38); the same magic at any other length, or a wrong byte in
    // the magic, is a plain invalid first page (34). Both codes
    // verified against the compiled C decoder's open error.
    let ranges = page_ranges(OGG);
    let first = &OGG[ranges[0].0..ranges[0].0 + ranges[0].1];
    let mut skeleton = b"fishead\0".to_vec();
    skeleton.resize(64, 0);
    let page = build_page(first, 0, 0x02, &lacing_for(skeleton.len()), &skeleton);
    let err = |bytes: &[u8]| match PullDecoder::try_open_memory(bytes) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    assert_eq!(err(&page), StbError::OggSkeletonNotSupported);
    match PushDecoder::open_pushdata(&page) {
        Err(e) => assert_eq!(e, StbError::OggSkeletonNotSupported),
        Ok(_) => panic!("push open must fail with the skeleton code"),
    }

    let mut short = skeleton.clone();
    short.truncate(63);
    let page = build_page(first, 0, 0x02, &lacing_for(short.len()), &short);
    assert_eq!(err(&page), StbError::InvalidFirstPage);

    let mut wrong = skeleton.clone();
    wrong[6] = b'X';
    let page = build_page(first, 0, 0x02, &lacing_for(wrong.len()), &wrong);
    assert_eq!(err(&page), StbError::InvalidFirstPage);
}

#[test]
fn pull_try_open_reports_comment_and_setup_errors() {
    use lynx_codecs_b::PullDecoder;
    let ranges = page_ranges(OGG);
    let first = &OGG[ranges[0].0..ranges[0].0 + ranges[0].1];
    let second = &OGG[ranges[1].0..ranges[1].0 + ranges[1].1];
    let audio = &OGG[ranges[2].0..ranges[2].0 + ranges[2].1];
    let packets = page_packets(second);
    assert_eq!(packets.len(), 2, "comment + setup");

    let rebuild = |comment: &[u8], setup: &[u8]| {
        let mut out = first.to_vec();
        out.extend_from_slice(&build_page(second, 1, 0, &lacing_for(comment.len()), comment));
        out.extend_from_slice(&build_page(second, 2, 0, &lacing_for(setup.len()), setup));
        let mut a = audio.to_vec();
        a[18..22].copy_from_slice(&3u32.to_le_bytes());
        set_page_crc(&mut a);
        out.extend_from_slice(&a);
        out
    };

    // Comment framing bit cleared -> VORBIS_invalid_setup in stb.
    let mut bad_comment = packets[0].clone();
    let last = bad_comment.len() - 1;
    bad_comment[last] &= !1;
    let err = match PullDecoder::try_open_memory(&rebuild(&bad_comment, &packets[1])) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    assert_eq!(err, StbError::InvalidSetup);

    // Setup packet type byte wrong -> VORBIS_invalid_setup in stb.
    let mut bad_setup = packets[1].clone();
    bad_setup[0] = 4;
    let err = match PullDecoder::try_open_memory(&rebuild(&packets[0], &bad_setup)) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    assert_eq!(err, StbError::InvalidSetup);
}

#[test]
fn push_get_error_reports_and_clears() {
    // Good stream: no error.
    let mut dec = PushDecoder::new();
    dec.push(OGG);
    dec.finish();
    let _ = dec.drain_frames();
    assert_eq!(dec.get_error(), StbError::NoError);

    // 17-channel id header: stb sets VORBIS_too_many_channels.
    let mut dec = PushDecoder::new();
    dec.push(&with_id_byte(11, 17));
    dec.finish();
    let _ = dec.drain_frames();
    assert!(dec.is_done());
    assert_eq!(dec.get_error(), StbError::TooManyChannels);
    assert_eq!(dec.get_error(), StbError::NoError, "get_error clears");
}

#[test]
fn pull_seek_past_end_sets_seek_invalid_and_clears() {
    use lynx_codecs_b::PullDecoder;
    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    assert_eq!(p.get_error(), StbError::NoError);
    assert!(!p.seek(11_026));
    assert_eq!(p.get_error(), StbError::SeekInvalid);
    assert_eq!(p.get_error(), StbError::NoError, "get_error clears");
    // seek_frame(length) succeeds on the last frame: stb oracle gives
    // sample_offset 10624 / file_offset 4784, and a 401-sample frame.
    assert!(p.seek_frame(11_025));
    assert_eq!(p.sample_offset(), 10_624);
    assert_eq!(p.file_offset(), 4_784);
    assert_eq!(p.get_error(), StbError::NoError);
    assert_eq!(p.get_frame_float().expect("last frame").samples(), 401);
    assert!(p.seek(0));
    assert_eq!(p.get_error(), StbError::NoError);
}

#[test]
fn pull_unknown_length_reports_cant_find_last_page_and_seek_errors() {
    use lynx_codecs_b::PullDecoder;
    // stb oracle (compiled C decoder): a headers-only stream and a
    // stream whose EOS page granule is -1 both report length 0 with
    // VORBIS_cant_find_last_page (36) on the first computation (and
    // silently 0 after, the result being cached); seek/seek_frame
    // then fail with VORBIS_seek_without_length (7) at any sample,
    // leaving the cursor untouched, while seek_start does not
    // consult the length and still rewinds when audio exists.
    let ranges = page_ranges(OGG);
    let headers_only = OGG[..ranges[2].0].to_vec();
    let mut neg = OGG.to_vec();
    let (s, l) = *ranges.last().unwrap();
    neg[s + 6..s + 14].copy_from_slice(&u64::MAX.to_le_bytes());
    let mut page = neg[s..s + l].to_vec();
    set_page_crc(&mut page);
    neg[s..s + l].copy_from_slice(&page);

    for bytes in [&headers_only, &neg] {
        let mut p = PullDecoder::open_memory(bytes).expect("opens");
        assert_eq!(p.get_error(), StbError::NoError);
        assert_eq!(p.stream_length_in_samples(), 0);
        assert_eq!(p.get_error(), StbError::CantFindLastPage);
        assert_eq!(p.stream_length_in_samples(), 0);
        assert_eq!(p.get_error(), StbError::NoError, "cached unknown length");
        assert!(!p.seek(0));
        assert_eq!(p.get_error(), StbError::SeekWithoutLength);
        assert!(!p.seek_frame(0));
        assert_eq!(p.get_error(), StbError::SeekWithoutLength);
        // The length check precedes the past-end check in stb.
        assert!(!p.seek(9_999));
        assert_eq!(p.get_error(), StbError::SeekWithoutLength);
    }

    // Headers-only: seek_start finds no packet to pump (false, no
    // error set) and sits just past the header pages.
    let mut p = PullDecoder::open_memory(&headers_only).expect("opens");
    assert!(!p.seek_start());
    assert_eq!(p.get_error(), StbError::NoError);
    assert_eq!(p.file_offset(), headers_only.len());
    assert!(p.get_frame_float().is_none());

    // Granule -1: audio still decodes, failed seeks keep the cursor,
    // and seek_start rewinds to the pumped first packet (offset 3754
    // in the C oracle, packet_end_offsets[3] here).
    let mut p = PullDecoder::open_memory(&neg).expect("opens");
    let first = p.get_frame_float().expect("first frame");
    assert_eq!(first.samples(), 384);
    assert_eq!(p.sample_offset(), 384);
    assert!(!p.seek(0));
    assert_eq!(p.get_error(), StbError::SeekWithoutLength);
    assert_eq!(p.sample_offset(), 384, "failed seek keeps the cursor");
    assert!(p.seek_start());
    assert_eq!(p.sample_offset(), 0);
    assert_eq!(p.file_offset(), packet_end_offsets(OGG)[3]);
    assert_eq!(p.get_frame_float().expect("frame").data, first.data);
}

#[test]
fn push_pull_only_apis_report_invalid_api_mixing() {
    // stb push mode: stream_length_*/seek*/get_frame_float all fail
    // with VORBIS_invalid_api_mixing (2) and return 0/false, verified
    // against the compiled C decoder's pushdata open.
    let mut dec = PushDecoder::new();
    dec.push(OGG);
    dec.finish();
    let _ = dec.drain_frames();
    assert_eq!(dec.get_error(), StbError::NoError);
    assert_eq!(dec.stream_length_in_samples(), 0);
    assert_eq!(dec.get_error(), StbError::InvalidApiMixing);
    assert_eq!(dec.stream_length_in_seconds(), 0.0);
    assert_eq!(dec.get_error(), StbError::InvalidApiMixing);
    assert!(!dec.seek(0));
    assert_eq!(dec.get_error(), StbError::InvalidApiMixing);
    assert!(!dec.seek_frame(0));
    assert_eq!(dec.get_error(), StbError::InvalidApiMixing);
    assert!(!dec.seek_start());
    assert_eq!(dec.get_error(), StbError::InvalidApiMixing);
    assert_eq!(dec.get_error(), StbError::NoError, "get_error clears");
    assert!(dec.is_done(), "the guards do not disturb the decoder");
}

#[test]
fn decode_memory_short_is_first_link_only_like_stb() {
    // stb_vorbis_decode_memory is pull-based: on a chained stream it
    // stops at the first link's EOS (11025 samples for tone+tone,
    // verified against the compiled C decoder), unlike crate::decode
    // and the pushdata surface, which decode both links.
    let mut chained = OGG.to_vec();
    chained.extend_from_slice(OGG);
    let (channels, shorts) = decode_memory_short(&chained).expect("decodes");
    assert_eq!(channels, 2);
    assert_eq!(shorts.len(), 11_025 * 2);
    assert_eq!((channels, shorts), decode_memory_short(OGG).expect("decodes"));
}

#[test]
fn pull_open_filename_and_decode_filename_short() {
    use lynx_codecs_b::{PullDecoder, decode_filename_short};
    use std::path::Path;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.ogg");
    let mut p = PullDecoder::try_open_filename(path).expect("opens");
    assert_eq!(p.info().channels, 2);
    assert_eq!(p.info().sample_rate, 22050);
    assert_eq!(p.stream_length_in_samples(), 11_025);
    assert!(PullDecoder::open_filename(path).is_some());

    // Unreadable path: stb's *error is VORBIS_file_open_failure (6).
    let missing = Path::new(path).with_file_name("no-such-fixture-xyz.ogg");
    match PullDecoder::try_open_filename(&missing) {
        Err(e) => assert_eq!(e, StbError::FileOpenFailure),
        Ok(_) => panic!("missing file must fail to open"),
    }
    assert_eq!(decode_filename_short(&missing), Err(StbError::FileOpenFailure));
    assert!(PullDecoder::open_filename(&missing).is_none());

    // Whole-file shorts equal the in-memory decode (single link), and
    // spot-check against the float decode's first sample.
    let (channels, rate, shorts) = decode_filename_short(path).expect("decodes");
    assert_eq!((channels, rate), (2, 22050));
    assert_eq!(shorts.len(), 11_025 * 2);
    let (mem_channels, mem_shorts) = decode_memory_short(OGG).expect("decodes");
    assert_eq!((channels, &shorts), (mem_channels, &mem_shorts));
    let whole = decode(OGG).expect("decodes");
    assert_eq!(shorts[0], float_to_short(whole.data[0][0]));
    assert_eq!(shorts[1], float_to_short(whole.data[1][0]));

    // A readable non-Vorbis file carries the header error instead.
    let garbage_path = std::env::temp_dir()
        .join(format!("lynx-codecs-b-garbage-{}.bin", std::process::id()));
    std::fs::write(&garbage_path, b"not ogg at all").expect("writes");
    let result = decode_filename_short(&garbage_path);
    let _ = std::fs::remove_file(&garbage_path);
    assert_eq!(result, Err(StbError::UnexpectedEof));
}

#[test]
fn pack_comment_reproduces_fixture_packet_except_vendor() {
    // _vorbis_pack_comment (libvorbis info.c): the packed packet is
    // byte-identical to the encoder's packet except the vendor field,
    // which encode always replaces with ENCODE_VENDOR_STRING.
    use lynx_codecs_b::comment::{ENCODE_VENDOR_STRING, parse};
    for bytes in [OGG, MONO, FLOOR0] {
        let ranges = page_ranges(bytes);
        let page = &bytes[ranges[1].0..ranges[1].0 + ranges[1].1];
        let raw = &page_packets(page)[0]; // the comment packet
        assert_eq!(raw[0], 3);
        let raw_vlen = u32::from_le_bytes(raw[7..11].try_into().unwrap()) as usize;

        let parsed = comment(bytes).expect("fixture comment");
        let packed = parsed.pack();
        assert_eq!(packed[0], 3);
        assert_eq!(&packed[1..7], b"vorbis");
        let packed_vlen = u32::from_le_bytes(packed[7..11].try_into().unwrap()) as usize;
        assert_eq!(&packed[11..11 + packed_vlen], ENCODE_VENDOR_STRING);
        // Everything after the vendor (count, comments, framing) matches
        // the fixture packet byte for byte.
        assert_eq!(&packed[11 + packed_vlen..], &raw[11 + raw_vlen..]);
        // And the packed packet parses back to the same comments.
        let back = parse(&packed).expect("packed packet parses");
        assert_eq!(back.comments, parsed.comments);
        assert_eq!(back.vendor, ENCODE_VENDOR_STRING);
    }
}

/// Byte offset just past each packet's last segment, derived here from
/// the page/segment layout alone (stb pull's stream pointer sits there
/// after reading a packet).
fn packet_end_offsets(bytes: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    for (start, _len) in page_ranges(bytes) {
        let seg_count = bytes[start + 26] as usize;
        let body_start = start + 27 + seg_count;
        let mut pos = body_start;
        for &l in &bytes[start + 27..body_start] {
            pos += l as usize;
            if l < 255 {
                out.push(pos);
            }
        }
    }
    out
}

#[test]
fn pull_file_offset_tracks_stb_stream_position() {
    use lynx_codecs_b::PullDecoder;
    let ends = packet_end_offsets(OGG);
    // ends[0..3] are the id/comment/setup packets; pull stores frames for
    // audio packets 1.. (packet 0 is pumped empty at open, as stb does).
    let audio = &ends[3..];
    assert!(audio.len() > 10);
    assert_eq!(*audio.last().unwrap(), OGG.len());

    let mut p = PullDecoder::open_memory(OGG).expect("opens");
    assert_eq!(p.file_offset(), audio[0], "first pumped audio packet");

    // Frame-by-frame: offset sits just past that frame's packet.
    let mut sizes = Vec::new();
    let mut i = 0usize;
    while let Some(f) = p.get_frame_float() {
        sizes.push(f.samples() as u64);
        assert_eq!(p.file_offset(), audio[i + 1], "frame {i}");
        i += 1;
    }
    assert_eq!(i + 1, audio.len());
    assert_eq!(p.file_offset(), OGG.len());

    let starts: Vec<u64> = sizes
        .iter()
        .scan(0u64, |acc, &s| {
            let at = *acc;
            *acc += s;
            Some(at)
        })
        .collect();
    let total: u64 = sizes.iter().sum();
    assert_eq!(total, 11_025);

    // seek_frame leaves the offset past the pumped previous packet.
    assert!(p.seek_frame(0));
    assert_eq!(p.file_offset(), audio[0]);
    assert!(p.seek_frame(starts[5]));
    assert_eq!(p.file_offset(), audio[5]);
    // seek reads the landed frame through.
    assert!(p.seek(starts[5]));
    assert_eq!(p.file_offset(), audio[6]);
    // seek(0) keeps seek_frame's offset (the pumped first packet):
    // stb's seek(0) reaches 0 via seek_start and reads no frame through.
    assert!(p.seek(0));
    assert_eq!(p.file_offset(), audio[0]);
    // Partial samples read: offset past the frame being consumed.
    let _ = p.get_samples_float(2, 10);
    assert_eq!(p.file_offset(), audio[1]);
    // Past the end: positioned at the last packet's end.
    assert!(p.seek(total));
    assert_eq!(p.file_offset(), OGG.len());
    assert!(!p.seek(total + 1));
    assert_eq!(p.file_offset(), OGG.len());
}

#[test]
fn pull_file_offset_is_section_relative() {
    use lynx_codecs_b::PullDecoder;
    let audio = &packet_end_offsets(OGG)[3..];
    let mut buf = vec![0xABu8; 100];
    buf.extend_from_slice(OGG);
    let mut p = PullDecoder::open_section(&buf, 100, OGG.len()).expect("opens");
    assert_eq!(p.file_offset(), audio[0]);
    while p.get_frame_float().is_some() {}
    assert_eq!(p.file_offset(), OGG.len(), "section-relative, not +100");
}

#[test]
fn info_temp_memory_required_matches_stb_formula_on_fixtures() {
    use lynx_codecs_b::PullDecoder;
    // Every fixture has blocksize_1 = 1024 (id byte 0xa9), so stb's
    // imdct_mem = 1024 * sizeof(float) / 2 = 2048; the classify branch
    // (channels * (ptr + max_part_read*ptr)) stays far below that for
    // these setups, as the unit test in vorbis.rs pins the formula.
    for bytes in [OGG, MONO, LONG, FLOOR0] {
        let pull = PullDecoder::open_memory(bytes).expect("opens");
        assert_eq!(pull.info().temp_memory_required, 2048);
        let mut dec = PushDecoder::new();
        dec.push(bytes);
        dec.finish();
        let _ = dec.drain_frames();
        assert_eq!(dec.info().expect("info").temp_memory_required, 2048);
    }
}

#[test]
fn info_setup_memory_matches_stb_get_info_on_fixtures() {
    use lynx_codecs_b::PullDecoder;
    // Expected values are stb_vorbis_get_info's fields from the C
    // decoder (third_party/stb_vorbis/stb_vorbis.c compiled on LP64,
    // stb_vorbis_open_filename + stb_vorbis_get_info): tone
    // setup_memory_required 148040 / setup_temp 7209, mono and long
    // 169600 / 128. (floor0.ogg is refused by stb with
    // VORBIS_feature_not_supported, so it has no C oracle values; this
    // port implements floor 0 and only the push/pull agreement is
    // pinned for it.)
    let cases: [(&[u8], usize, usize); 3] = [
        (OGG, 148_040, 7_209),
        (MONO, 169_600, 128),
        (LONG, 169_600, 128),
    ];
    for (bytes, setup_mem, setup_temp) in cases {
        let pull = PullDecoder::open_memory(bytes).expect("opens");
        assert_eq!(pull.info().setup_memory_required, setup_mem);
        assert_eq!(pull.info().setup_temp_memory_required, setup_temp);
        let mut dec = PushDecoder::new();
        dec.push(bytes);
        dec.finish();
        let _ = dec.drain_frames();
        let info = dec.info().expect("info");
        assert_eq!(info.setup_memory_required, setup_mem);
        assert_eq!(info.setup_temp_memory_required, setup_temp);
    }
    let pull = PullDecoder::open_memory(FLOOR0).expect("opens");
    let mut dec = PushDecoder::new();
    dec.push(FLOOR0);
    dec.finish();
    let _ = dec.drain_frames();
    let info = dec.info().expect("info");
    assert_eq!(info.setup_memory_required, pull.info().setup_memory_required);
    assert_eq!(
        info.setup_temp_memory_required,
        pull.info().setup_temp_memory_required
    );
    assert!(info.setup_memory_required > 0);
}

#[test]
fn open_pushdata_consumes_through_setup_packet() {
    // stb_vorbis_open_pushdata: *data_used = f->stream - data after
    // start_decoder, i.e. just past the setup packet (packet index 2).
    let setup_end = packet_end_offsets(OGG)[2];
    let (mut dec, consumed) = PushDecoder::open_pushdata(OGG).expect("opens");
    assert_eq!(consumed, setup_end);
    assert!(dec.info().is_some());
    // The rest of the block was buffered by the open: frames decode to
    // the whole-buffer result, first frame empty as stb pushdata does.
    dec.finish();
    let frames = dec.drain_frames();
    assert_eq!(frames[0].samples(), 0);
    let mut data: Vec<Vec<f32>> = vec![Vec::new(), Vec::new()];
    for f in &frames {
        for (c, ch) in f.data.iter().enumerate() {
            data[c].extend_from_slice(ch);
        }
    }
    assert_eq!(data, decode(OGG).expect("decodes").data);
}

#[test]
fn open_pushdata_truncated_block_needs_more_data() {
    let err = |bytes: &[u8]| match PushDecoder::open_pushdata(bytes) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    let setup_end = packet_end_offsets(OGG)[2];
    for cut in [0usize, 40, 58, 162, setup_end - 1] {
        assert_eq!(err(&OGG[..cut]), StbError::NeedMoreData, "cut {cut}");
    }
    // No Ogg page at all: stb's push scan waits for more input too.
    assert_eq!(err(b"hello, no ogg here"), StbError::NeedMoreData);
    // Exactly through the setup packet's page: opens.
    let (dec, consumed) = PushDecoder::open_pushdata(&OGG[..setup_end]).expect("opens");
    assert_eq!(consumed, setup_end);
    assert!(dec.info().is_some());
}

#[test]
fn open_pushdata_invalid_headers_report_stb_errors() {
    let err = |bytes: &[u8]| match PushDecoder::open_pushdata(bytes) {
        Ok(_) => panic!("expected open failure"),
        Err(e) => e,
    };
    assert_eq!(err(&with_id_byte(11, 0)), StbError::InvalidFirstPage);
    assert_eq!(err(&with_id_byte(11, 17)), StbError::TooManyChannels);
    assert_eq!(err(&with_id_byte(28, 0)), StbError::InvalidSetup);
    assert_eq!(err(&with_id_byte(29, 0)), StbError::InvalidFirstPage);
    assert_eq!(err(&with_id_byte(0, 2)), StbError::InvalidFirstPage);
    // A channel-count mutant desyncs the 2-channel setup packet's
    // per-channel mapping parse: InvalidSetup, as stb would report.
    assert_eq!(err(&with_id_byte(11, 3)), StbError::InvalidSetup);
}

#[test]
fn pack_id_header_reproduces_fixture_packets() {
    // _vorbis_pack_info (libvorbis info.c): repacking each fixture's
    // parsed id-header fields must reproduce its id packet byte for byte.
    use lynx_codecs_b::IdHeader;
    for bytes in [OGG, MONO, LONG, FLOOR0] {
        let (start, len) = page_ranges(bytes)[0];
        let page = &bytes[start..start + len];
        let raw = &page_packets(page)[0];
        assert_eq!(raw.len(), 30);
        let u32at = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
        let i32at = |at: usize| i32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
        let h = IdHeader {
            channels: raw[11],
            sample_rate: u32at(12),
            bitrate_upper: i32at(16),
            bitrate_nominal: i32at(20),
            bitrate_lower: i32at(24),
            blocksize0: 1 << (raw[28] & 15),
            blocksize1: 1 << (raw[28] >> 4),
        };
        assert_eq!(h.pack().unwrap(), raw.to_vec());
    }
}

#[test]
fn push_file_offset_is_zero_like_stb() {
    let mut dec = PushDecoder::new();
    assert_eq!(dec.file_offset(), 0);
    dec.push(OGG);
    dec.finish();
    let _ = dec.drain_frames();
    assert_eq!(dec.file_offset(), 0);
}

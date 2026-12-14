//! End-to-end decoding tests against a short Ogg Vorbis fixture.
//!
//! `tone.ogg` is a 0.5 s stereo 22050 Hz sine mix encoded with libvorbis;
//! `tone_stb.f32` is the interleaved f32 reference produced by the C
//! stb_vorbis decoder from `third_party/stb_vorbis`. Both decoders implement
//! the Vorbis specification, so the PCM is compared with a tolerance (the
//! Rust port uses the reference MDCT rather than stb's hand-unrolled one).

use lynx_codecs_b::{
    PushDecoder, PushInfo, comment, convert_short_interleaved, decode, decode_from,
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

    // seek past end: false, at end, reads empty; seek(length) true at end.
    assert!(!p.seek(total + 1));
    assert!(p.at_end());
    assert!(p.get_samples_float(1, 10)[0].is_empty());
    assert!(p.seek(total));
    assert!(p.at_end());
    assert!(!p.seek_frame(total));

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

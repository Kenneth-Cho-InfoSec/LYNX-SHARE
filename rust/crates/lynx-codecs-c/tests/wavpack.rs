//! Decode checked-in WavPack fixtures (generated with the official C encoder)
//! and compare the PCM exactly against the reference `wvunpack --raw` dump.

use std::path::PathBuf;

use lynx_codecs_c::{WavpackFile, decode_wavpack};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn expected_samples(raw: &[u8], bytes_per_sample: i32) -> Vec<i32> {
    match bytes_per_sample {
        1 => raw.iter().map(|&b| b as i32 - 128).collect(), // WAV 8-bit is unsigned
        2 => raw
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as i32)
            .collect(),
        3 => raw
            .chunks_exact(3)
            .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], 0]) << 8) >> 8)
            .collect(),
        _ => raw
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
    }
}

fn decode_pcm(name: &str) -> (Vec<i32>, i32, i32, bool) {
    let wv = std::fs::read(fixture(name)).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    let channels = file.num_channels() as usize;
    let bytes = file.bytes_per_sample();
    let is_float = file.is_float();
    let mut out = Vec::new();
    let chunk = 333usize;
    let mut buffer = vec![0i32; chunk * channels];

    loop {
        let got = file.unpack_samples(&mut buffer, chunk as u32) as usize;
        if got == 0 {
            break;
        }
        out.extend_from_slice(&buffer[..got * channels]);
    }

    (out, channels as i32, bytes, is_float)
}

fn check_fixture(name: &str) {
    let (pcm, channels, bytes, is_float) = decode_pcm(name);
    let raw = std::fs::read(fixture(&name.replace(".wv", ".raw"))).unwrap();
    let expected = expected_samples(&raw, bytes);

    assert_eq!(
        pcm.len(),
        expected.len(),
        "{name}: decoded sample count differs (channels={channels}, bytes={bytes})"
    );

    for (i, (a, b)) in pcm.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            a, b,
            "{name}: sample {i} differs (decoded {a}, expected {b}, float={is_float})"
        );
    }
}

#[test]
fn mono16() {
    check_fixture("mono16.wv");
}

#[test]
fn stereo16() {
    check_fixture("stereo16.wv");
}

#[test]
fn stereo16_fast() {
    check_fixture("stereo16_fast.wv");
}

#[test]
fn stereo16_high() {
    check_fixture("stereo16_high.wv");
}

#[test]
fn stereo16_veryhigh() {
    check_fixture("stereo16_veryhigh.wv");
}

#[test]
fn stereo16_joint() {
    check_fixture("stereo16_joint.wv");
}

#[test]
fn stereo8() {
    check_fixture("stereo8.wv");
}

#[test]
fn stereo24() {
    check_fixture("stereo24.wv");
}

#[test]
fn stereo32() {
    check_fixture("stereo32.wv");
}

#[test]
fn float32() {
    check_fixture("float32.wv");
}

#[test]
fn hybrid_lossy() {
    check_fixture("hybrid.wv");
}

#[test]
fn multi_block() {
    check_fixture("long16_blocks.wv");
}

#[test]
fn wrapper_reports_format() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.num_channels(), 2);
    assert_eq!(file.sample_rate(), 44100);
    assert_eq!(file.bits_per_sample(), 16);
    assert_eq!(file.total_samples(), 1500);
}

#[test]
fn wrapper_decode_produces_normalized_channels() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let decoded = decode_wavpack(&wv).expect("decodes");
    assert_eq!(decoded.sample_rate, 44100.0);
    assert_eq!(decoded.channels.len(), 2);
    assert_eq!(decoded.channels[0].len(), 1500);
    assert!(decoded.channels.iter().flatten().all(|v| v.is_finite()));
    assert!(decoded.channels.iter().flatten().all(|v| v.abs() <= 1.0));
}

#[test]
fn truncated_input_never_panics() {
    let wv = std::fs::read(fixture("stereo16_high.wv")).unwrap();

    for len in [0usize, 1, 3, 4, 31, 32, 33, 64, 100, 500, wv.len() / 2, wv.len() - 1] {
        let slice = &wv[..len.min(wv.len())];
        let _ = decode_wavpack(slice);

        if let Ok(mut file) = WavpackFile::open(slice) {
            let channels = file.num_channels().max(1) as usize;
            let mut buffer = vec![0i32; 64 * channels];
            for _ in 0..8 {
                if file.unpack_samples(&mut buffer, 64) == 0 {
                    break;
                }
            }
        }
    }
}

#[test]
fn corrupted_input_never_panics() {
    let wv = std::fs::read(fixture("stereo24.wv")).unwrap();

    // Deterministic byte mutations, including the header and metadata areas.
    let mut state = 0x1234_5678u32;
    for round in 0..200 {
        let mut bad = wv.clone();
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let pos = (state as usize) % bad.len();
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        bad[pos] ^= (state as u8) | 1;

        let _ = decode_wavpack(&bad);

        if let Ok(mut file) = WavpackFile::open(&bad) {
            let channels = file.num_channels().max(1) as usize;
            let mut buffer = vec![0i32; 128 * channels];
            for _ in 0..4 {
                if file.unpack_samples(&mut buffer, 128) == 0 {
                    break;
                }
            }
        }
        let _ = round;
    }
}

#[test]
fn multichannel_decodes_all_streams() {
    use lynx_codecs_c::OPEN_NORMALIZE;

    let wv = std::fs::read(fixture("multi6.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE).unwrap();
    assert_eq!(file.num_channels(), 6);

    let channels = file.num_channels() as usize;
    let mut pcm = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 {
            break;
        }
        pcm.extend_from_slice(&buffer[..got * channels]);
    }

    let raw = std::fs::read(fixture("multi6.raw")).unwrap();
    let expected = expected_samples(&raw, 2);
    assert_eq!(pcm, expected);
}

#[test]
fn multichannel_is_rejected_by_the_two_channel_wrapper() {
    let wv = std::fs::read(fixture("multi6.wv")).unwrap();
    // The C++ wrapper opens with OPEN_2CH_MAX and then rejects > 2 channels.
    assert!(decode_wavpack(&wv).is_none());
}

#[test]
fn dsd_is_reported_as_unsupported() {
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    match WavpackFile::open(&wv) {
        Ok(_) => panic!("DSD should not be accepted"),
        Err(e) => assert!(e.contains("DSD"), "unexpected error: {e}"),
    }
    assert!(decode_wavpack(&wv).is_none());
}

#[test]
fn dsd_as_pcm() {
    use lynx_codecs_c::{OPEN_DSD_AS_PCM, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_AS_PCM | OPEN_NORMALIZE).unwrap();
    assert!(file.is_dsd());
    let channels = file.num_channels() as usize;
    let mut pcm = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 { break; }
        pcm.extend_from_slice(&buffer[..got * channels]);
    }
    let raw = std::fs::read(fixture("dsd_pcm.raw")).unwrap();
    let expected = expected_samples(&raw, 3);
    assert_eq!(pcm, expected);
}

#[test]
fn dsd_mono_as_pcm() {
    use lynx_codecs_c::{OPEN_DSD_AS_PCM, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd_mono.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_AS_PCM | OPEN_NORMALIZE).unwrap();
    assert!(file.is_dsd());
    assert_eq!(file.num_channels(), 1);
    let channels = file.num_channels() as usize;
    let mut pcm = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 { break; }
        pcm.extend_from_slice(&buffer[..got * channels]);
    }
    let raw = std::fs::read(fixture("dsd_mono_pcm.raw")).unwrap();
    let expected = expected_samples(&raw, 3);
    assert_eq!(pcm, expected);
}

#[test]
fn dsd_stored_as_pcm() {
    use lynx_codecs_c::{OPEN_DSD_AS_PCM, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd_stored.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_AS_PCM | OPEN_NORMALIZE).unwrap();
    assert!(file.is_dsd());
    let channels = file.num_channels() as usize;
    let mut pcm = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 { break; }
        pcm.extend_from_slice(&buffer[..got * channels]);
    }
    let raw = std::fs::read(fixture("dsd_stored_pcm.raw")).unwrap();
    let expected = expected_samples(&raw, 3);
    assert_eq!(pcm, expected);
}

#[test]
fn dsd_native() {
    use lynx_codecs_c::{OPEN_DSD_NATIVE, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
    assert!(file.is_dsd());
    let channels = file.num_channels() as usize;
    let mut out = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 { break; }
        // Native DSD bytes are returned as low bytes of i32 samples.
        for &s in &buffer[..got * channels] { out.push((s & 0xff) as u8); }
    }
    let expected = std::fs::read(fixture("dsd.raw")).unwrap();
    assert_eq!(out, expected);
}

#[test]
fn dsd_mono_native() {
    use lynx_codecs_c::{OPEN_DSD_NATIVE, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd_mono.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
    let channels = file.num_channels() as usize;
    let mut out = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 { break; }
        for &s in &buffer[..got * channels] { out.push((s & 0xff) as u8); }
    }
    let expected = std::fs::read(fixture("dsd_mono.raw")).unwrap();
    assert_eq!(out, expected);
}

#[test]
fn dsd_stored_native() {
    use lynx_codecs_c::{OPEN_DSD_NATIVE, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd_stored.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
    let channels = file.num_channels() as usize;
    let mut out = Vec::new();
    let mut buffer = vec![0i32; 257 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 {
            break;
        }
        for &s in &buffer[..got * channels] {
            out.push((s & 0xff) as u8);
        }
    }
    let expected = std::fs::read(fixture("dsd_stored.raw")).unwrap();
    assert_eq!(out, expected);
}

#[test]
fn hybrid_mono() {
    check_fixture("hybrid_mono.wv");
}

#[test]
fn false_stereo() {
    check_fixture("false_stereo.wv");
}

#[test]
fn stereo32_full_range() {
    check_fixture("stereo32_big.wv");
}

#[test]
fn float_mixed_exponents_and_zeros() {
    check_fixture("floatmix.wv");
}

fn check_correction_fixture(stem: &str) {
    let wv = std::fs::read(fixture(&format!("{stem}.wv"))).unwrap();
    let wvc = std::fs::read(fixture(&format!("{stem}.wvc"))).unwrap();
    let raw = std::fs::read(fixture(&format!("{stem}.raw"))).unwrap();

    let mut file = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
    let channels = file.num_channels() as usize;
    let bytes = file.bytes_per_sample();
    let mut pcm = Vec::new();
    let mut buffer = vec![0i32; 333 * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, 333) as usize;
        if got == 0 {
            break;
        }
        pcm.extend_from_slice(&buffer[..got * channels]);
    }

    let expected = expected_samples(&raw, bytes);
    assert_eq!(pcm, expected, "mismatch for {stem}");
}

#[test]
fn hybrid_lossless_stereo() {
    check_correction_fixture("hybrid_lossless");
}

#[test]
fn hybrid_lossless_cross() {
    check_correction_fixture("hybrid_lossless_cross");
}

#[test]
fn hybrid_lossless_float() {
    check_correction_fixture("hybrid_lossless_float");
}

#[test]
fn hybrid_lossless_mono() {
    check_correction_fixture("hybrid_lossless_mono");
}

// --- WavpackSeekSample64 (unpack_seek.c) ---------------------------------
// Seeking then decoding must yield exactly the sequential decode from the
// target frame (the decimated-DSD case excepted: see below).

fn decode_rest(file: &mut WavpackFile, channels: usize) -> Vec<i32> {
    let mut out = Vec::new();
    let chunk = 333usize;
    let mut buffer = vec![0i32; chunk * channels];
    loop {
        let got = file.unpack_samples(&mut buffer, chunk as u32) as usize;
        if got == 0 {
            break;
        }
        out.extend_from_slice(&buffer[..got * channels]);
    }
    out
}

#[test]
fn seek_within_block_matches_sequential() {
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();

    assert!(file.seek_sample(1000));
    assert_eq!(file.sample_index(), 1000);
    assert!((file.progress() - 1000.0 / 1500.0).abs() < 1e-12);
    assert_eq!(decode_rest(&mut file, ch), full[1000 * ch..]);

    // Backward seek inside the loaded block re-inits the stream.
    assert!(file.seek_sample(200));
    assert_eq!(file.sample_index(), 200);
    assert_eq!(decode_rest(&mut file, ch), full[200 * ch..]);

    assert!(file.seek_sample(0));
    assert_eq!(decode_rest(&mut file, ch), full);
}

#[test]
fn seek_across_blocks_matches_sequential() {
    let (full, channels, _, _) = decode_pcm("long16_blocks.wv");
    let ch = channels as usize;
    let wv = std::fs::read(fixture("long16_blocks.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    let total = file.total_samples();
    assert!(total > 1000, "fixture should span blocks, total={total}");

    for target in [total / 2, 0, total - 1, 1, total / 3] {
        assert!(file.seek_sample64(target), "seek to {target}");
        assert_eq!(file.sample_index(), target);
        assert_eq!(
            decode_rest(&mut file, ch),
            full[target as usize * ch..],
            "seek to {target}"
        );
    }
}

#[test]
fn seek_out_of_range_fails_and_keeps_position() {
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    let total = file.total_samples();

    assert!(!file.seek_sample64(total));
    assert!(!file.seek_sample64(-1));
    assert!(!file.seek_sample(u32::MAX));
    assert_eq!(file.sample_index(), 0);
    assert_eq!(decode_rest(&mut file, ch), full);
}

#[test]
fn seek_fails_in_streaming_mode() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_STREAMING};
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_STREAMING | OPEN_NORMALIZE | OPEN_2CH_MAX)
            .unwrap();
    assert!(!file.seek_sample(10));
}

#[test]
fn seek_hybrid_lossless_matches_raw() {
    let wv = std::fs::read(fixture("hybrid_lossless.wv")).unwrap();
    let wvc = std::fs::read(fixture("hybrid_lossless.wvc")).unwrap();
    let raw = std::fs::read(fixture("hybrid_lossless.raw")).unwrap();

    let (ch, bytes, total) = {
        let file = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
        (
            file.num_channels() as usize,
            file.bytes_per_sample(),
            file.total_samples(),
        )
    };
    let expected = expected_samples(&raw, bytes);
    let target = total / 2;

    let mut file = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
    assert!(file.seek_sample64(target));
    assert_eq!(file.sample_index(), target);
    assert_eq!(decode_rest(&mut file, ch), expected[target as usize * ch..]);
}

#[test]
fn seek_multichannel_matches_sequential() {
    use lynx_codecs_c::OPEN_NORMALIZE;
    let wv = std::fs::read(fixture("multi6.wv")).unwrap();

    let mut file = WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE).unwrap();
    let ch = file.num_channels() as usize;
    let total = file.total_samples();
    let full = decode_rest(&mut file, ch);

    let target = total / 2;
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE).unwrap();
    assert!(file.seek_sample64(target));
    assert_eq!(file.sample_index(), target);
    assert_eq!(decode_rest(&mut file, ch), full[target as usize * ch..]);
}

#[test]
fn seek_dsd_native_matches_raw_slice() {
    use lynx_codecs_c::{OPEN_DSD_NATIVE, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let expected = std::fs::read(fixture("dsd.raw")).unwrap();

    let decode_native = |file: &mut WavpackFile, ch: usize| -> Vec<u8> {
        let mut out = Vec::new();
        let mut buffer = vec![0i32; 257 * ch];
        loop {
            let got = file.unpack_samples(&mut buffer, 257) as usize;
            if got == 0 {
                break;
            }
            for &s in &buffer[..got * ch] {
                out.push((s & 0xff) as u8);
            }
        }
        out
    };

    let (ch, total) = {
        let file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
        (file.num_channels() as usize, file.total_samples())
    };
    let target = total / 3;

    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
    assert!(file.seek_sample64(target));
    assert_eq!(file.sample_index(), target);
    assert_eq!(decode_native(&mut file, ch), expected[target as usize * ch..]);
}

#[test]
fn seek_dsd_as_pcm_positions_and_decodes() {
    use lynx_codecs_c::{OPEN_DSD_AS_PCM, OPEN_NORMALIZE};
    // C resets the decimation filter on seek and decodes up to 16 warm-up
    // frames, so post-seek PCM need not equal the sequential slice near the
    // target; the position and remaining length must still be exact.
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_AS_PCM | OPEN_NORMALIZE).unwrap();
    let ch = file.num_channels() as usize;
    let total = file.total_samples();

    assert!(file.seek_sample(500));
    assert_eq!(file.sample_index(), 500);
    assert_eq!(decode_rest(&mut file, ch).len(), (total - 500) as usize * ch);

    // Targets below 16 take the samples_to_decode path from sample 0.
    assert!(file.seek_sample(3));
    assert_eq!(file.sample_index(), 3);
    assert_eq!(decode_rest(&mut file, ch).len(), (total - 3) as usize * ch);
}

// --- Seek property tests ---------------------------------------------------
// Deterministic LCG (no extra dev-dependencies): random seek sequences must
// reproduce the sequential decode from every target, with sample_index and
// progress tracking each seek and partial read exactly.

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: i64) -> i64 {
        debug_assert!(n > 0);
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) % n as u64) as i64
    }
}

fn check_random_seeks(
    file: &mut WavpackFile,
    full: &[i32],
    ch: usize,
    total: i64,
    rng: &mut Lcg,
    iterations: usize,
) {
    for _ in 0..iterations {
        let target = rng.below(total);
        assert!(file.seek_sample64(target), "seek to {target}");
        assert_eq!(file.sample_index(), target);
        assert!(
            (file.progress() - target as f64 / total as f64).abs() < 1e-12,
            "progress at {target}"
        );

        // Partial read before the next seek: position must advance by got.
        let partial = rng.below(300).min(total - target) as usize;
        let mut buf = vec![0i32; partial * ch];
        assert_eq!(file.unpack_samples(&mut buf, partial as u32) as usize, partial);
        assert_eq!(buf, full[target as usize * ch..(target as usize + partial) * ch]);
        assert_eq!(file.sample_index(), target + partial as i64);

        assert_eq!(
            decode_rest(file, ch),
            full[(target as usize + partial) * ch..],
            "audio after seek to {target} + {partial}"
        );
    }
}

#[test]
fn seek_random_sequences_match_sequential_pcm() {
    for (name, seed, iterations) in [
        ("stereo16.wv", 1u64, 40),
        ("long16_blocks.wv", 2, 30),
        ("mono16.wv", 3, 30),
        ("stereo24.wv", 4, 25),
    ] {
        let (full, channels, _, _) = decode_pcm(name);
        let ch = channels as usize;
        let wv = std::fs::read(fixture(name)).unwrap();
        let mut file = WavpackFile::open(&wv).unwrap();
        let total = file.total_samples();
        assert_eq!(full.len(), total as usize * ch, "{name} fixture shape");
        check_random_seeks(&mut file, &full, ch, total, &mut Lcg(seed), iterations);
    }
}

#[test]
fn seek_random_sequences_match_sequential_hybrid_lossless() {
    let wv = std::fs::read(fixture("hybrid_lossless.wv")).unwrap();
    let wvc = std::fs::read(fixture("hybrid_lossless.wvc")).unwrap();

    let (ch, total) = {
        let f = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
        (f.num_channels() as usize, f.total_samples())
    };
    let mut seq = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
    let full = decode_rest(&mut seq, ch);

    let mut file = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
    check_random_seeks(&mut file, &full, ch, total, &mut Lcg(5), 25);
}

#[test]
fn seek_random_sequences_match_sequential_multichannel() {
    use lynx_codecs_c::OPEN_NORMALIZE;
    let wv = std::fs::read(fixture("multi6.wv")).unwrap();

    let mut seq = WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE).unwrap();
    let ch = seq.num_channels() as usize;
    let total = seq.total_samples();
    let full = decode_rest(&mut seq, ch);

    let mut file = WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE).unwrap();
    check_random_seeks(&mut file, &full, ch, total, &mut Lcg(6), 20);
}

fn decode_native_rest(file: &mut WavpackFile, ch: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buffer = vec![0i32; 257 * ch];
    loop {
        let got = file.unpack_samples(&mut buffer, 257) as usize;
        if got == 0 {
            break;
        }
        for &s in &buffer[..got * ch] {
            out.push((s & 0xff) as u8);
        }
    }
    out
}

#[test]
fn seek_random_sequences_match_raw_dsd_native() {
    use lynx_codecs_c::{OPEN_DSD_NATIVE, OPEN_NORMALIZE};
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let raw = std::fs::read(fixture("dsd.raw")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_NATIVE | OPEN_NORMALIZE).unwrap();
    let ch = file.num_channels() as usize;
    let total = file.total_samples();
    let mut rng = Lcg(7);

    for _ in 0..25 {
        let target = rng.below(total);
        assert!(file.seek_sample64(target), "seek to {target}");
        assert_eq!(file.sample_index(), target);
        assert_eq!(decode_native_rest(&mut file, ch), raw[target as usize * ch..]);
    }
}

#[test]
fn seek_random_sequences_dsd_as_pcm_keep_invariants() {
    use lynx_codecs_c::{OPEN_DSD_AS_PCM, OPEN_NORMALIZE};
    // PCM near the target differs from sequential by design (C decimation
    // reset); position, progress and remaining length must hold exactly.
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let mut file = WavpackFile::open_with_flags(&wv, OPEN_DSD_AS_PCM | OPEN_NORMALIZE).unwrap();
    let ch = file.num_channels() as usize;
    let total = file.total_samples();
    let mut rng = Lcg(8);

    for _ in 0..25 {
        let target = rng.below(total);
        assert!(file.seek_sample64(target), "seek to {target}");
        assert_eq!(file.sample_index(), target);
        assert!((file.progress() - target as f64 / total as f64).abs() < 1e-12);
        assert_eq!(
            decode_rest(&mut file, ch).len(),
            (total - target) as usize * ch,
            "remaining length after seek to {target}"
        );
        assert_eq!(file.sample_index(), total);
        assert_eq!(file.progress(), 1.0);
    }
}

#[test]
fn seek_position_progress_invariants() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    let total = file.total_samples();
    assert_eq!(file.sample_index(), 0);
    assert_eq!(file.progress(), 0.0);

    let mut buf = vec![0i32; 100 * 2];
    assert_eq!(file.unpack_samples(&mut buf, 100), 100);
    assert_eq!(file.sample_index(), 100);
    assert!((file.progress() - 100.0 / total as f64).abs() < 1e-12);

    assert!(file.seek_sample64(total - 1));
    assert_eq!(file.sample_index(), total - 1);
    assert!((file.progress() - (total - 1) as f64 / total as f64).abs() < 1e-12);

    assert_eq!(decode_rest(&mut file, 2).len(), 2);
    assert_eq!(file.sample_index(), total);
    assert_eq!(file.progress(), 1.0);

    // Re-seeking to the current position is a no-op positionally.
    assert!(file.seek_sample64(total - 1));
    assert!(file.seek_sample64(total - 1));
    assert_eq!(file.sample_index(), total - 1);

    assert!(file.seek_sample(0));
    assert_eq!(file.progress(), 0.0);
}

// --- WavpackGetMD5Sum -------------------------------------------------------
// No checked-in fixture carries an MD5 sum, so one is synthesized in-test:
// a trailing dummy block (block_samples=0) holding an ID_MD5_CHECKSUM
// metadata entry (id 0x26 per wavpack.h), exactly as the encoder writes it.

/// Append a trailing dummy block (block_samples=0) holding one metadata
/// entry with an even-length payload.
fn append_meta_block(wv: &[u8], meta_id: u8, payload: &[u8]) -> Vec<u8> {
    assert_eq!(payload.len() % 2, 0);
    let mut out = wv.to_vec();
    let total = 32 + 2 + payload.len();
    let mut blk = vec![0u8; total];
    blk[0..4].copy_from_slice(b"wvpk");
    blk[4..8].copy_from_slice(&((total - 8) as u32).to_le_bytes());
    blk[8..10].copy_from_slice(&0x410u16.to_le_bytes());
    blk[32] = meta_id;
    blk[33] = (payload.len() / 2) as u8;
    blk[34..].copy_from_slice(payload);
    out.extend(blk);
    out
}

fn append_md5_block(wv: &[u8], sum: &[u8; 16]) -> Vec<u8> {
    append_meta_block(wv, 0x26, sum) // ID_MD5_CHECKSUM
}

/// Insert `count` dummy blocks (block_samples=0) after the first block of
/// `wv`, each holding one metadata entry of `chunk` bytes (odd length, so the
/// block's `ckSize` stays even as `read_next_header` requires) written in the
/// `ID_LARGE` form (id | 0x80, 4-byte word count) plus `ID_ODD_SIZE` (0x40).
/// Each block stays under the 1 MiB limit `read_next_header` enforces.
fn insert_wrapper_blocks(wv: &[u8], chunk: usize, count: usize) -> Vec<u8> {
    assert_eq!(chunk % 2, 1);
    let words = (chunk / 2 + 1) as u32;
    let first = u32::from_le_bytes([wv[4], wv[5], wv[6], wv[7]]) as usize + 8;

    let mut out = wv[..first].to_vec();
    for _ in 0..count {
        let total = 32 + 5 + chunk;
        let mut blk = vec![0u8; 32];
        blk[0..4].copy_from_slice(b"wvpk");
        blk[4..8].copy_from_slice(&((total - 8) as u32).to_le_bytes());
        blk[8..10].copy_from_slice(&0x410u16.to_le_bytes());
        blk.push(0x21 | 0x80 | 0x40); // ID_RIFF_HEADER | ID_LARGE | ID_ODD_SIZE
        blk.extend_from_slice(&words.to_le_bytes());
        blk.resize(total, 0xa5);
        out.extend_from_slice(&blk);
    }
    out.extend_from_slice(&wv[first..]);
    out
}

#[test]
fn md5_sum_defaults_to_none() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.md5_sum(), None);
    assert_eq!(file.mode() & 0x800, 0); // MODE_MD5 clear
}

#[test]
fn md5_sum_returns_stored_checksum() {
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let sum: [u8; 16] = [
        0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd,
        0xef,
    ];
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = append_md5_block(&plain, &sum);

    let mut file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.md5_sum(), Some(sum));
    assert_ne!(file.mode() & 0x800, 0); // MODE_MD5 set
    // The appended dummy block must not change decoded audio.
    assert_eq!(decode_rest(&mut file, ch), full);
    assert_eq!(file.md5_sum(), Some(sum));
}

// --- APEv2 / ID3v1 tags (tags.c: load_tag) ----------------------------------
// No checked-in fixture carries a tag and no encoder is available here, so
// tags are synthesized per the APE_Tag_Hdr/ID3_Tag layouts in
// wavpack_local.h and appended/prepended to a real fixture.

fn ape_header_bytes(version: i32, length: i32, count: i32, flags: u32) -> [u8; 32] {
    let mut h = [0u8; 32];
    h[0..8].copy_from_slice(b"APETAGEX");
    h[8..12].copy_from_slice(&version.to_le_bytes());
    h[12..16].copy_from_slice(&length.to_le_bytes());
    h[16..20].copy_from_slice(&count.to_le_bytes());
    h[20..24].copy_from_slice(&flags.to_le_bytes());
    h
}

fn ape_item_bytes(key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut v = key.to_vec();
    v.push(0);
    v.extend((value.len() as u32).to_le_bytes());
    v.extend(0u32.to_le_bytes());
    v.extend(value);
    v
}

fn sample_tag_items() -> Vec<u8> {
    let mut v = ape_item_bytes(b"Title", b"Hello");
    v.extend(ape_item_bytes(b"Artist", b"Someone"));
    v
}

fn with_ape_footer(wv: &[u8], items: &[u8], count: i32) -> Vec<u8> {
    let mut out = wv.to_vec();
    out.extend(items);
    out.extend(ape_header_bytes(2000, (items.len() + 32) as i32, count, 0));
    out
}

fn with_id3(wv: &[u8], title: &str) -> Vec<u8> {
    let mut out = wv.to_vec();
    let mut tag = vec![0u8; 128];
    tag[0..3].copy_from_slice(b"TAG");
    tag[3..3 + title.len()].copy_from_slice(title.as_bytes());
    tag[93..97].copy_from_slice(b"1999");
    tag[127] = 17;
    out.extend(tag);
    out
}

#[test]
fn ape_footer_tag_loaded_only_with_open_tags() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_ape_footer(&plain, &sample_tag_items(), 2);

    // C loads tags only when OPEN_TAGS/OPEN_EDIT_TAGS is requested.
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.valid_tag(), 0);
    assert_eq!(file.mode() & 0x110, 0);

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), b'A');
    assert!(file.editable_tag());
    assert_eq!(file.tag().ape_header.unwrap().item_count, 2);
    assert_eq!(file.tag().get(b"Title"), Some(b"Hello".as_slice()));
    assert_eq!(file.tag().get(b"artist"), Some(b"Someone".as_slice()));
    assert_ne!(file.mode() & 0x10, 0); // MODE_VALID_TAG
    assert_ne!(file.mode() & 0x100, 0); // MODE_APETAG
    assert_eq!(decode_rest(&mut file, ch), full);
}

#[test]
fn id3v1_tag_at_eof() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_id3(&plain, "Song");

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), b'T');
    let id3 = file.tag().id3.unwrap();
    assert_eq!(id3.title(), b"Song");
    assert_eq!(id3.year(), b"1999");
    assert_eq!(id3.genre(), 17);
    assert_ne!(file.mode() & 0x10, 0);
    assert_eq!(file.mode() & 0x100, 0);
    assert_eq!(decode_rest(&mut file, ch), full);
}

#[test]
fn ape_before_id3_prefers_ape() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_id3(&with_ape_footer(&plain, &sample_tag_items(), 2), "Song");

    let file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), b'A');
    assert!(file.tag().id3.is_none());
    assert_eq!(file.tag().get(b"Title"), Some(b"Hello".as_slice()));
}

#[test]
fn ape_header_at_start_read_only_and_edit_rejected() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_EDIT_TAGS, OPEN_NORMALIZE, OPEN_TAGS};
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let items = sample_tag_items();
    let mut wv = ape_header_bytes(
        2000,
        (items.len() + 32) as i32,
        2,
        0x2000_0000, // APE_TAG_THIS_IS_HEADER
    )
    .to_vec();
    wv.extend(&items);
    wv.extend(&plain);

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), b'A');
    assert!(!file.editable_tag());
    assert_eq!(file.tag().get(b"Title"), Some(b"Hello".as_slice()));
    assert_eq!(decode_rest(&mut file, ch), full);

    // C: OPEN_EDIT_TAGS with a begins-file tag fails the open.
    match WavpackFile::open_with_flags(
        &wv,
        OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_EDIT_TAGS,
    ) {
        Ok(_) => panic!("begins-file tag must reject OPEN_EDIT_TAGS"),
        Err(e) => assert!(e.contains("can't edit tags"), "unexpected error: {e}"),
    }
}

#[test]
fn corrupt_ape_footer_yields_no_tag_but_decodes() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();

    // Wrong version in footer: tag ignored, audio unaffected.
    let mut wv = plain.clone();
    wv.extend(ape_header_bytes(1000, 64, 1, 0));
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), 0);

    // Oversized length claim (> APE_TAG_MAX_LENGTH): also ignored.
    let mut wv = plain;
    wv.extend(ape_header_bytes(2000, 1024 * 1024 * 16 + 32, 1, 0));
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();
    assert_eq!(file.valid_tag(), 0);
    assert_eq!(decode_rest(&mut file, channels as usize), full);
}

// --- RIFF wrapper export (read_wrapper_data) --------------------------------

/// The 44-byte RIFF header payload stored in `stereo16.wv`'s first block
/// (extracted from the fixture; the canonical WAV header for its audio).
const STEREO16_RIFF_HEADER: [u8; 44] = [
    0x52, 0x49, 0x46, 0x46, 0x94, 0x17, 0x00, 0x00, 0x57, 0x41, 0x56, 0x45, 0x66, 0x6d, 0x74, 0x20,
    0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x44, 0xac, 0x00, 0x00, 0x10, 0xb1, 0x02, 0x00,
    0x04, 0x00, 0x10, 0x00, 0x64, 0x61, 0x74, 0x61, 0x70, 0x17, 0x00, 0x00,
];

#[test]
fn mode_and_format_constants_match_wavpack_h() {
    use lynx_codecs_c::*;
    // OPEN_* values from wavpack.h.
    assert_eq!(OPEN_FILE_UTF8, 0x80);
    assert_eq!(OPEN_THREADS_SHFT, 12);
    assert_eq!(OPEN_THREADS_MASK, 0xf000);
    assert_eq!(OPEN_NO_CHECKSUM, 0x800);

    // MODE_* bits line up with mode() on real fixtures.
    let wv = std::fs::read(fixture("stereo16_fast.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_ne!(file.mode() & MODE_FAST, 0);
    assert_ne!(file.mode() & MODE_LOSSLESS, 0);
    assert_eq!(file.mode() & MODE_FLOAT, 0);
    // No stored format: WP_FORMAT_WAV (0), as C's default.
    assert_eq!(file.file_format(), WP_FORMAT_WAV);

    let wv = std::fs::read(fixture("float32.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_ne!(file.mode() & MODE_FLOAT, 0);
}

#[test]
fn wrapper_riff_header_requires_open_wrapper() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();

    // Without OPEN_WRAPPER nothing is collected (C read_wrapper_data gate).
    let file = WavpackFile::open(&wv).unwrap();
    assert!(file.wrapper_data().is_empty());
    assert_eq!(file.wrapper_bytes(), 0);

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    assert_eq!(file.wrapper_bytes(), 44);

    file.free_wrapper();
    assert!(file.wrapper_data().is_empty());
    assert_eq!(file.wrapper_bytes(), 0);
}

// --- WavpackCloseFile / free_tag (common_utils.c, tags.c) ------------------

#[test]
fn close_releases_wrapper_tag_and_streams() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS, OPEN_WRAPPER};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_ape_footer(&plain, &sample_tag_items(), 2);

    let mut file = WavpackFile::open_with_flags(
        &wv,
        OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS | OPEN_WRAPPER,
    )
    .unwrap();
    assert_eq!(file.wrapper_bytes(), 44);
    assert_eq!(file.num_tag_items(false), 2);
    assert_eq!(file.num_samples_in_frame() > 0, true);

    file.close();
    // Wrapper freed, APE tag data freed (free_tag), streams emptied.
    assert!(file.wrapper_data().is_empty());
    assert!(file.tag().ape_data.is_empty());
    assert_eq!(file.num_tag_items(false), 0);
    assert_eq!(file.get_tag_item(b"Title", false), None);
    assert_eq!(file.num_samples_in_frame(), 0);
    // C quirk: free_tag releases only the data buffer, so the header
    // struct still reports a valid APE tag.
    assert_eq!(file.valid_tag(), b'A');
    // A closed file decodes nothing further.
    let mut buffer = vec![0i32; 16];
    assert_eq!(file.unpack_samples(&mut buffer, 8), 0);
    // Idempotent: a second close (and the drop at scope exit) is a no-op.
    file.close();
}

#[test]
fn close_callback_fires_once_on_close_or_drop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn record(_file: &mut WavpackFile<'_>) {
        CALLS.fetch_add(1, Ordering::SeqCst);
    }
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();

    let mut file = WavpackFile::open(&wv).unwrap();
    file.install_close_callback(Some(record));
    file.close();
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    drop(file); // callback was taken by close(): not fired again
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);

    {
        let mut file = WavpackFile::open(&wv).unwrap();
        file.install_close_callback(Some(record));
        file.install_close_callback(None); // cleared before drop
    }
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);

    {
        let mut file = WavpackFile::open(&wv).unwrap();
        file.install_close_callback(Some(record));
    } // drop runs close(), firing the callback
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
}

#[test]
fn free_tag_leaves_id3_and_header_intact() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_id3(&plain, "Song");
    let file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS).unwrap();

    let mut tag = *file.tag();
    tag.free_tag();
    // C frees only ape_tag_data: the ID3v1 struct is untouched.
    assert_eq!(tag.valid_tag(), b'T');
    assert!(tag.ape_data.is_empty());
    assert_eq!(tag.id3.unwrap().title(), b"Song");
    assert_eq!(tag.get_tag_item(b"Title", false), Some(b"Song".as_slice()));

    // Freeing an empty tag is a no-op.
    let mut empty = lynx_codecs_c::LoadedTag::default();
    empty.free_tag();
    assert_eq!(empty.valid_tag(), 0);
}

#[test]
fn wrapper_trailer_and_alt_gating() {
    use lynx_codecs_c::{
        OPEN_2CH_MAX, OPEN_ALT_TYPES, OPEN_NORMALIZE, OPEN_WRAPPER,
    };
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    // ID_RIFF_TRAILER (0x22) then ID_ALT_TRAILER (0x24) payloads.
    let wv = append_meta_block(&plain, 0x22, b"TRAILER!");
    let wv = append_meta_block(&wv, 0x24, b"ALT!");

    // C timing: only the header is available at open; the trailer is
    // picked up by WavpackSeekTrailingWrapper (seek_eof_information).
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    file.seek_trailing_wrapper();
    let mut expected = STEREO16_RIFF_HEADER.to_vec();
    expected.extend(b"TRAILER!");
    assert_eq!(file.wrapper_data(), expected.as_slice());

    // ALT trailer needs OPEN_ALT_TYPES, in both capture paths.
    let mut file = WavpackFile::open_with_flags(
        &wv,
        OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER | OPEN_ALT_TYPES,
    )
    .unwrap();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    file.seek_trailing_wrapper();
    expected.extend(b"ALT!");
    assert_eq!(file.wrapper_data(), expected.as_slice());
}

#[test]
fn wrapper_trailer_captured_on_decode_to_eof() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = append_meta_block(&plain, 0x22, b"TRAILER!");

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    // Decoding into the trailing block runs read_wrapper_data on it.
    assert_eq!(decode_rest(&mut file, channels as usize), full);
    let mut expected = STEREO16_RIFF_HEADER.to_vec();
    expected.extend(b"TRAILER!");
    assert_eq!(file.wrapper_data(), expected.as_slice());
}

#[test]
fn seek_trailing_wrapper_gating_and_position() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = append_meta_block(&plain, 0x22, b"TRAILER!");

    // Without OPEN_WRAPPER the seek collects nothing (C gate).
    let mut file = WavpackFile::open(&wv).unwrap();
    file.seek_trailing_wrapper();
    assert!(file.wrapper_data().is_empty());

    // With OPEN_WRAPPER it appends the trailer and restores position:
    // decoding afterwards matches the sequential decode exactly.
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    let mut buffer = vec![0i32; 100 * ch];
    assert_eq!(file.unpack_samples(&mut buffer, 100), 100);
    let pos = file.sample_index();
    file.seek_trailing_wrapper();
    assert_eq!(file.sample_index(), pos);
    let mut expected = STEREO16_RIFF_HEADER.to_vec();
    expected.extend(b"TRAILER!");
    assert_eq!(file.wrapper_data(), expected.as_slice());
    let rest = decode_rest(&mut file, ch);
    assert_eq!(rest.len() + 100 * ch, full.len());
    assert_eq!(&full[100 * ch..], rest.as_slice());
}

#[test]
fn wrapper_scan_survives_truncated_trailing_block() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut wv = append_meta_block(&plain, 0x22, b"TRAILER!");
    wv.truncate(wv.len() - 3); // cut inside the trailer block

    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    // Header wrapper from the first block survives; the truncated trailer
    // block contributes nothing (at open, on the EOF seek, or on decode)
    // and nothing panics.
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    file.seek_trailing_wrapper();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    assert_eq!(file.md5_sum(), None);
}

#[test]
fn empty_wrapper_payload_is_skipped() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    // C's read_wrapper_data appends only when byte_length is non-zero.
    let wv = append_meta_block(&plain, 0x21, b"");
    let file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert_eq!(file.wrapper_data(), &STEREO16_RIFF_HEADER);
    assert_eq!(file.wrapper_bytes(), 44);
}

// C's WavpackUnpackSamples stops reading blocks once the wrapper buffer is
// full (`wrapper_bytes >= MAX_WRAPPER_BYTES`, 16 MiB): the samples after the
// loaded block are never decoded. The limit is a strict >=, so one byte less
// still decodes the whole file.
#[test]
fn full_wrapper_stops_block_reading() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_WRAPPER};
    const MAX_WRAPPER_BYTES: usize = 16 * 1024 * 1024;

    let plain = std::fs::read(fixture("long16_blocks.wv")).unwrap();

    let mut file = WavpackFile::open(&plain).unwrap();
    let total = file.total_samples() as u32;
    let channels = file.num_channels() as usize;
    let mut buf = vec![0i32; total as usize * channels];
    assert_eq!(file.unpack_samples(&mut buf, total), total);

    // Wrapper blocks inserted after the first audio block: 33 chunks of
    // 524289 bytes is over the 16 MiB cap, 31 chunks is under it.
    const CHUNK: usize = 524289;
    let wv = insert_wrapper_blocks(&plain, CHUNK, 33);
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert!(file.wrapper_bytes() as usize >= MAX_WRAPPER_BYTES);
    let mut buf = vec![0i32; total as usize * channels];
    let got = file.unpack_samples(&mut buf, total);
    assert!(got > 0 && got < total, "got {got} of {total}");

    // Under the cap: no truncation.
    let wv = insert_wrapper_blocks(&plain, CHUNK, 31);
    let mut file =
        WavpackFile::open_with_flags(&wv, OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_WRAPPER).unwrap();
    assert!((file.wrapper_bytes() as usize) < MAX_WRAPPER_BYTES);
    let mut buf = vec![0i32; total as usize * channels];
    assert_eq!(file.unpack_samples(&mut buf, total), total);
}

// --- MD5 hardening ----------------------------------------------------------

#[test]
fn md5_sum_last_entry_wins_and_bad_length_ignored() {
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let first = [0x11u8; 16];
    let second = [0x22u8; 16];

    // Two MD5 dummy blocks: process_metadata overwrites, last one wins.
    let wv = append_md5_block(&append_md5_block(&plain, &first), &second);
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.md5_sum(), Some(second));

    // A 14-byte ID_MD5_CHECKSUM entry is not a valid sum (C: len == 16).
    let wv = append_meta_block(&plain, 0x26, &[0x33u8; 14]);
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.md5_sum(), None);
    assert_eq!(file.mode() & 0x800, 0);
}

// --- Deterministic metadata fuzz ---------------------------------------------
// Mutated block headers / metadata (sizes, ids, counts, APE fields) must
// never panic; wrapper/tag/MD5/progress invariants must hold for anything
// that opens. Payload flips inside checksum-free trailing blocks must not
// change decoded audio.

const ALL_FLAGS: u32 = lynx_codecs_c::OPEN_NORMALIZE
    | lynx_codecs_c::OPEN_2CH_MAX
    | lynx_codecs_c::OPEN_WRAPPER
    | lynx_codecs_c::OPEN_TAGS
    | lynx_codecs_c::OPEN_ALT_TYPES;

fn assert_metadata_invariants(file: &WavpackFile) {
    assert_eq!(file.wrapper_bytes() as usize, file.wrapper_data().len());
    assert!(file.wrapper_data().len() <= 16777216 + 1048576);
    match file.valid_tag() {
        0 => {
            assert!(file.tag().ape_header.is_none());
            assert!(file.tag().id3.is_none());
            assert!(file.tag().ape_data.is_empty());
        }
        b'A' => {
            assert!(file.tag().ape_header.is_some());
            assert!(file.tag().id3.is_none());
        }
        b'T' => assert_eq!(file.tag().id3.unwrap().raw.len(), 128),
        other => panic!("valid_tag {other:#x}"),
    }
    assert_eq!(file.editable_tag(), !file.tag().tag_begins_file);
    let _ = file.tag().items(); // parsing must not panic
    if file.md5_sum().is_some() {
        assert_ne!(file.mode() & 0x800, 0, "MODE_MD5 with a stored sum");
    }
    let p = file.progress();
    assert!(p.is_finite() && p >= -1.0, "progress {p}");
}

fn decode_bounded(file: &mut WavpackFile, max_iters: usize) -> u32 {
    let ch = file.num_channels().max(1) as usize;
    let mut buf = vec![0i32; 129 * ch];
    let mut frames = 0u32;
    for _ in 0..max_iters {
        let got = file.unpack_samples(&mut buf, 129);
        if got == 0 {
            break;
        }
        frames += got;
    }
    frames
}

fn check_mutated(wv: &[u8]) {
    if let Ok(mut file) = WavpackFile::open_with_flags(wv, ALL_FLAGS) {
        assert_metadata_invariants(&file);
        decode_bounded(&mut file, 200);
        assert_metadata_invariants(&file);
    }
}

const SEAM_BYTES: [u8; 12] = [
    0x00, 0x01, 0x02, 0x10, 0x1f, 0x20, 0x26, 0x3f, 0x40, 0x7f, 0x80, 0xff,
];

#[test]
fn metadata_byte_mutation_fuzz_never_panics() {
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut rng = Lcg(0xC0FFEE);
    for _ in 0..600 {
        let mut bad = plain.clone();
        // Bias toward the header/metadata region, sometimes anywhere.
        let pos = if rng.below(2) == 0 {
            rng.below(600.min(bad.len() as i64)) as usize
        } else {
            rng.below(bad.len() as i64) as usize
        };
        if rng.below(2) == 0 {
            bad[pos] ^= (rng.below(255) as u8) | 1;
        } else {
            bad[pos] = SEAM_BYTES[rng.below(SEAM_BYTES.len() as i64) as usize];
        }
        check_mutated(&bad);
    }
}

#[test]
fn header_field_mutation_fuzz_never_panics() {
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let base = plain
        .windows(4)
        .position(|w| w == b"wvpk")
        .expect("fixture has a block header");

    let u32_cases: &[(usize, &[u32])] = &[
        (4, &[0, 1, 22, 23, 24, 25, 26, 30, 0xffff, 0x10000, 0xffff_fffe, 0xffff_ffff]),
        (12, &[0, 1, 1500, 0xffff_ffff]),
        (16, &[0, 1, 1500, 0xffff_ffff]),
        (20, &[0, 1, 1500, 0x2_ffff, 0x3_0000, 0xffff_ffff]),
        (24, &[0, 0xffff_ffff, 0x8000_0000, 0x1800, 0x1000_0000]),
    ];
    for &(off, values) in u32_cases {
        for &v in values {
            let mut bad = plain.clone();
            bad[base + off..base + off + 4].copy_from_slice(&v.to_le_bytes());
            check_mutated(&bad);
        }
    }
    for &v in &[0u16, 1, 0x400, 0x401, 0x402, 0x410, 0x411, 0xffff] {
        let mut bad = plain.clone();
        bad[base + 8..base + 10].copy_from_slice(&v.to_le_bytes());
        check_mutated(&bad);
    }
    // Metadata id/length bytes of the first block, one seam value at a time.
    for pos in (base + 32)..(base + 200).min(plain.len()) {
        let mut bad = plain.clone();
        bad[pos] = SEAM_BYTES[(pos * 7) % SEAM_BYTES.len()];
        check_mutated(&bad);
    }
}

#[test]
fn tag_area_mutation_fuzz_never_panics() {
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let base = with_id3(&with_ape_footer(&plain, &sample_tag_items(), 2), "Song");
    let tag_start = base.len() - 32 - 128 - sample_tag_items().len();
    let mut rng = Lcg(0x7A6);

    for _ in 0..400 {
        let mut bad = base.clone();
        match rng.below(3) {
            0 => {
                // Byte flip inside the tag area.
                let pos = tag_start + rng.below((base.len() - tag_start) as i64) as usize;
                bad[pos] = SEAM_BYTES[rng.below(SEAM_BYTES.len() as i64) as usize];
            }
            1 => {
                // Stomp a random u32 in the APE footer descriptor.
                let desc = base.len() - 128 - 32;
                let off = desc + rng.below(32) as usize;
                let v = rng.below(1 << 20) as u32;
                bad[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
            _ => {
                // Truncate inside the tag.
                bad.truncate(tag_start + rng.below((base.len() - tag_start) as i64) as usize);
            }
        }
        check_mutated(&bad);
    }
}

#[test]
fn metadata_truncation_fuzz_never_panics() {
    let wv = std::fs::read(fixture("hybrid_lossless.wv")).unwrap();
    let wvc = std::fs::read(fixture("hybrid_lossless.wvc")).unwrap();
    let mut len = 0usize;
    while len <= wv.len() {
        let slice = &wv[..len];
        if let Ok(mut file) = WavpackFile::open_with_flags_and_correction(slice, ALL_FLAGS, &wvc) {
            assert_metadata_invariants(&file);
            decode_bounded(&mut file, 60);
            assert_metadata_invariants(&file);
        }
        len += 29;
    }
}

#[test]
fn audio_unchanged_when_trailing_metadata_payloads_corrupt() {
    let (full, channels, _, _) = decode_pcm("stereo16.wv");
    let ch = channels as usize;
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();

    // RIFF trailer payload flips (checksum-free trailing block): wrapper
    // bytes change, audio does not.
    let wv = append_meta_block(&plain, 0x22, b"TRAILER!");
    let payload_off = wv.len() - 8;
    for i in 0..8 {
        let mut bad = wv.clone();
        bad[payload_off + i] ^= 0xff;
        let mut file = WavpackFile::open_with_flags(&bad, ALL_FLAGS).unwrap();
        assert_eq!(decode_rest(&mut file, ch), full, "trailer flip {i}");
    }

    // MD5 payload flips: stored sum follows the bytes; audio unchanged.
    let sum = [0x5au8; 16];
    let wv = append_md5_block(&plain, &sum);
    let mut expected = sum;
    expected[3] ^= 0xff;
    let mut bad = wv.clone();
    let flip = bad.len() - 16 + 3;
    bad[flip] ^= 0xff;
    let mut file = WavpackFile::open(&bad).unwrap();
    assert_eq!(file.md5_sum(), Some(expected));
    assert_eq!(decode_rest(&mut file, ch), full);
}

// --- Information getters (`common_utils.c`) ---------------------------------
// Expected values follow the C formulas in WavpackGetMode / GetRatio /
// GetAverageBitrate / GetInstantBitrate / GetChannelIdentities / etc.,
// evaluated on the checked-in fixtures (encoder-produced config blocks).

#[test]
fn info_getters_on_stereo16() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.version(), 5);
    assert_eq!(file.file_format(), 0);
    assert_eq!(file.file_extension(), "wav");
    assert_eq!(file.qualify_mode(), 0);
    assert_eq!(file.channel_mask(), 3);
    assert_eq!(file.reduced_channels(), 2);
    assert_eq!(file.num_channels(), 2);
    assert_eq!(file.float_norm_exp(), 127); // OPEN_NORMALIZE: 127 + offset 0
    assert_eq!(file.channel_identities(), vec![1, 2, 0]);
    let mut reorder = [9u8; 4];
    assert_eq!(file.channel_layout(&mut reorder), 0);
    assert_eq!(reorder, [9u8; 4]); // nothing stored, buffer untouched
    assert_eq!(file.file_size64(), wv.len() as i64);
    assert_eq!(file.file_size(), wv.len() as u32);
    assert_eq!(file.num_samples(), 1500);
    assert_eq!(file.sample_index32(), 0);
    assert!(file.error_message().is_empty());
    assert!(!file.lossy_blocks());
    // Ratio: input / (total * channels * bytes_per_sample), C formula.
    let expected_ratio = wv.len() as f64 / (1500.0 * 2.0 * 2.0);
    assert!((file.ratio() - expected_ratio).abs() < 1e-12);
    // 1500 samples at 44.1 kHz is < 0.1 s, so average bitrate is 0.0 (C).
    assert_eq!(file.average_bitrate(true), 0.0);
    assert_eq!(file.average_bitrate(false), 0.0);
    assert_eq!(lynx_codecs_c::library_version(), (5 << 16) | (7 << 8));
    assert_eq!(lynx_codecs_c::library_version_string(), "5.7.0");
}

#[test]
fn info_getters_mono_and_multichannel_masks() {
    let wv = std::fs::read(fixture("mono16.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.channel_mask(), 4);
    assert_eq!(file.reduced_channels(), 1);
    assert_eq!(file.channel_identities(), vec![3, 0]);

    let wv = std::fs::read(fixture("multi6.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.channel_mask(), 63);
    assert_eq!(file.reduced_channels(), 2); // OPEN_2CH_MAX in open()
    assert_eq!(file.num_channels(), 6);
    assert_eq!(file.channel_identities(), vec![1, 2, 3, 4, 5, 6, 0]);
    // Without OPEN_2CH_MAX the reduced count is the real count.
    let file = WavpackFile::open_with_flags(&wv, 0x10).unwrap();
    assert_eq!(file.reduced_channels(), 6);
}

#[test]
fn mode_bits_fast_high_veryhigh() {
    // MODE_LOSSLESS 0x2 | MODE_FAST 0x40.
    let wv = std::fs::read(fixture("stereo16_fast.wv")).unwrap();
    assert_eq!(WavpackFile::open(&wv).unwrap().mode(), 0x42);
    // MODE_LOSSLESS | MODE_HIGH 0x20 (no VERY_HIGH for 0x410 streams).
    let wv = std::fs::read(fixture("stereo16_high.wv")).unwrap();
    assert_eq!(WavpackFile::open(&wv).unwrap().mode(), 0x22);
    // LOSSLESS|HIGH|EXTRA|VERY_HIGH|(xmode 3 << 12) = 0x34a2.
    let wv = std::fs::read(fixture("stereo16_veryhigh.wv")).unwrap();
    assert_eq!(WavpackFile::open(&wv).unwrap().mode(), 0x34a2);
    // MODE_FLOAT 0x8 | MODE_LOSSLESS.
    let wv = std::fs::read(fixture("float32.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.mode(), 0xa);
    assert!(file.is_float());
    // Without OPEN_NORMALIZE, float_norm_exp is the stored ID_FLOAT_INFO
    // byte (127 in this fixture).
    let file = WavpackFile::open_with_flags(&wv, 0x8).unwrap();
    assert_eq!(file.float_norm_exp(), 127);
}

#[test]
fn mode_bits_hybrid_and_correction() {
    let wv = std::fs::read(fixture("hybrid_lossless.wv")).unwrap();
    let wvc = std::fs::read(fixture("hybrid_lossless.wvc")).unwrap();
    // HYBRID 0x4 | DNS 0x8000 (dynamic shaping, stream 0x410 >= 0x407).
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.mode(), 0x8004);
    // With correction: also MODE_LOSSLESS | MODE_WVC.
    let file = WavpackFile::open_with_correction(&wv, &wvc).unwrap();
    assert_eq!(file.mode(), 0x8007);
    assert_eq!(file.file_size64(), (wv.len() + wvc.len()) as i64);
    let expected_ratio = (wv.len() + wvc.len()) as f64 / (1500.0 * 2.0 * 2.0);
    assert!((file.ratio() - expected_ratio).abs() < 1e-12);
}

#[test]
fn info_getters_dsd_qualify_and_extension() {
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let file = WavpackFile::open_with_flags(&wv, 0x10 | 0x8 | 0x100).unwrap(); // OPEN_DSD_NATIVE
    assert_eq!(file.file_extension(), "dsf");
    assert_eq!(file.file_format(), 4);
    assert_eq!(file.qualify_mode(), 0x50); // QMODE_DSD_LSB_FIRST | QMODE_DSD_IN_BLOCKS
    assert_eq!(file.mode() & 0xff_0000, 0x50 << 16);
    assert_eq!(file.native_sample_rate(), file.sample_rate() * 8);
}

#[test]
fn instant_and_average_bitrate_on_long_blocks() {
    let wv = std::fs::read(fixture("long16_blocks.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    // 9000 samples at 44.1 kHz > 0.1 s, so the average bitrate is real.
    let expected = wv.len() as f64 * 8.0 / (9000.0 / 44100.0);
    assert!((file.average_bitrate(true) - expected).abs() < 1e-6);
    assert!((file.average_bitrate(false) - expected).abs() < 1e-6); // no .wvc
    // Instant bitrate uses the first block: 128 samples at 44.1 kHz.
    assert!(file.instant_bitrate() > 0.0);
    let mut buf = vec![0i32; 256];
    assert_eq!(file.unpack_samples(&mut buf, 128), 128);
    assert!(file.instant_bitrate() > 0.0);
    assert_eq!(file.sample_index32(), 128);
}

#[test]
fn alt_extension_and_new_config_from_trailing_block() {
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();

    // ID_ALT_EXTENSION (0x28): alphanumeric bytes only, "d-sf" -> "dsf".
    let wv = append_meta_block(&plain, 0x28, b"d-sf");
    let mut file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.file_extension(), "wav");
    decode_rest(&mut file, 2);
    assert_eq!(file.file_extension(), "dsf");

    // ID_NEW_CONFIG_BLOCK (0x2a): format 3, qmode 0x21, layout 0x010002,
    // reordering [1, 9] with 9 >= nchans clamped to 0.
    let wv = append_meta_block(&plain, 0x2a, &[3, 0x21, 0x01, 2, 1, 9]);
    let mut file = WavpackFile::open(&wv).unwrap();
    decode_rest(&mut file, 2);
    assert_eq!(file.file_format(), 3);
    assert_eq!(file.qualify_mode(), 0x21);
    assert_eq!(file.version(), 5);
    let mut reorder = [0u8; 4];
    assert_eq!(file.channel_layout(&mut reorder), 0x010002);
    assert_eq!(&reorder[..2], &[1, 0]);
}

// --- Tag item getters (`WavpackGetTagItem*`, slice semantics) ----------------
// `tag_utils.c` is absent from the vendored tree; classes come from the APE
// item flags (`APE_TAG_TYPE_BINARY`) and ID3v1 fields from the struct order
// in `wavpack_local.h`. Tags synthesized on a real fixture, as above.

fn ape_item_bytes_flags(key: &[u8], flags: u32, value: &[u8]) -> Vec<u8> {
    let mut v = key.to_vec();
    v.push(0);
    v.extend((value.len() as u32).to_le_bytes());
    v.extend(flags.to_le_bytes());
    v.extend(value);
    v
}

#[test]
fn tag_item_getters_on_ape_fixture() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut items = ape_item_bytes(b"Title", b"Hello");
    items.extend(ape_item_bytes_flags(b"Cover", 1, &[0, 1, 0, 255])); // binary
    items.extend(ape_item_bytes(b"Artist", b"Someone"));
    let wv = with_ape_footer(&plain, &items, 3);
    let flags = OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS;
    let file = WavpackFile::open_with_flags(&wv, flags).unwrap();

    assert_eq!(file.num_tag_items(false), 2);
    assert_eq!(file.num_tag_items(true), 1);
    assert_eq!(file.get_tag_item(b"title", false), Some(b"Hello".as_slice()));
    assert_eq!(file.get_tag_item(b"Cover", false), None);
    assert_eq!(
        file.get_tag_item(b"cover", true),
        Some([0u8, 1, 0, 255].as_slice())
    );
    let item = file.get_tag_item_indexed(1, false).unwrap();
    assert_eq!(item.key, b"Artist");
    assert_eq!(item.value, b"Someone");
    assert_eq!(file.get_tag_item_indexed(2, false), None);
    assert_eq!(file.get_tag_item_indexed(0, true).unwrap().key, b"Cover");

    // Without OPEN_TAGS nothing is loaded, so every getter is empty.
    let file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.num_tag_items(false), 0);
    assert_eq!(file.num_tag_items(true), 0);
    assert_eq!(file.get_tag_item(b"Title", false), None);
    assert_eq!(file.get_tag_item_indexed(0, false), None);
}

#[test]
fn tag_item_getters_on_id3_fixture() {
    use lynx_codecs_c::{OPEN_2CH_MAX, OPEN_NORMALIZE, OPEN_TAGS};
    let plain = std::fs::read(fixture("stereo16.wv")).unwrap();
    let wv = with_id3(&plain, "Song"); // Title + Year 1999 set by the helper
    let flags = OPEN_NORMALIZE | OPEN_2CH_MAX | OPEN_TAGS;
    let file = WavpackFile::open_with_flags(&wv, flags).unwrap();

    assert_eq!(file.num_tag_items(false), 2);
    assert_eq!(file.num_tag_items(true), 0);
    assert_eq!(file.get_tag_item(b"Title", false), Some(b"Song".as_slice()));
    assert_eq!(file.get_tag_item(b"year", false), Some(b"1999".as_slice()));
    assert_eq!(file.get_tag_item(b"Artist", false), None);
    let item = file.get_tag_item_indexed(0, false).unwrap();
    assert_eq!(item.key, b"Title");
    assert_eq!(file.get_tag_item_indexed(2, false), None);
}

// --- Samples in frame + config snapshot -------------------------------------
// `WavpackGetNumSamplesInFrame` has no in-repo call site; expected values
// are the fixture block headers' `block_samples` (128-sample blocks in
// long16_blocks.wv, single 1500-sample blocks elsewhere, 8192 for DSD).
// Config expectations follow the decode-side fill in `open_utils.c`.

#[test]
fn num_samples_in_frame_tracks_current_block() {
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.num_samples_in_frame(), 1500);
    let mut buf = vec![0i32; 8192];
    assert_eq!(file.unpack_samples(&mut buf, 1500), 1500);
    assert_eq!(file.num_samples_in_frame(), 1500);

    let wv = std::fs::read(fixture("long16_blocks.wv")).unwrap();
    let mut file = WavpackFile::open(&wv).unwrap();
    assert_eq!(file.num_samples_in_frame(), 128);
    assert_eq!(file.unpack_samples(&mut buf, 128), 128);
    assert_eq!(file.unpack_samples(&mut buf, 1), 1); // crosses into next block
    assert_eq!(file.num_samples_in_frame(), 128);

    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let file = WavpackFile::open_with_flags(&wv, 0x10 | 0x8 | 0x100).unwrap();
    assert_eq!(file.num_samples_in_frame(), 8192);
}

#[test]
fn config_snapshot_on_stereo16_and_veryhigh() {
    use lynx_codecs_c::{CONFIG_EXTRA_MODE, CONFIG_HIGH_FLAG, CONFIG_VERY_HIGH_FLAG};
    let wv = std::fs::read(fixture("stereo16.wv")).unwrap();
    let file = WavpackFile::open(&wv).unwrap();
    let config = file.config();
    assert_eq!(config.num_channels, 2);
    assert_eq!(config.channel_mask, 3);
    assert_eq!(config.bits_per_sample, 16);
    assert_eq!(config.bytes_per_sample, 2);
    assert_eq!(config.sample_rate, 44100);
    assert_eq!(config.xmode, 0);
    assert_eq!(config.qmode, 0);
    assert_eq!(config.md5_read, 0);
    assert_eq!(config.bitrate, 0.0); // encode-only, zero on decode
    assert_eq!(config.block_samples, 0);
    assert_eq!(config.flags & 0xff, wv[24] as u32); // low header flag byte

    let wv = std::fs::read(fixture("stereo16_veryhigh.wv")).unwrap();
    let config = WavpackFile::open(&wv).unwrap().config();
    assert_eq!(config.xmode, 3);
    assert_ne!(config.flags & CONFIG_EXTRA_MODE, 0);
    assert_ne!(config.flags & CONFIG_HIGH_FLAG, 0);
    assert_ne!(config.flags & CONFIG_VERY_HIGH_FLAG, 0);
}

#[test]
fn config_snapshot_dsd_float_and_hybrid() {
    use lynx_codecs_c::{CONFIG_DYNAMIC_SHAPING, CONFIG_HYBRID_FLAG, QMODE_DSD_AUDIO};
    // DSD: config rate is the header rate (88200); sample_rate() applies
    // the x4 DSD multiplier. Bits/bytes follow OPEN_DSD_NATIVE.
    let wv = std::fs::read(fixture("dsd.wv")).unwrap();
    let file = WavpackFile::open_with_flags(&wv, 0x10 | 0x8 | 0x100).unwrap();
    let config = file.config();
    assert_eq!(config.bits_per_sample, 8);
    assert_eq!(config.bytes_per_sample, 1);
    assert_eq!(config.sample_rate, 88200);
    assert_eq!(config.qmode & QMODE_DSD_AUDIO, QMODE_DSD_AUDIO & 0x10);
    assert_eq!(file.sample_rate(), 352800);

    let wv = std::fs::read(fixture("float32.wv")).unwrap();
    let config = WavpackFile::open(&wv).unwrap().config();
    assert_eq!(config.bits_per_sample, 32);
    assert_eq!(config.bytes_per_sample, 4);
    assert_eq!(config.float_norm_exp, 127);

    let wv = std::fs::read(fixture("hybrid_lossless.wv")).unwrap();
    let config = WavpackFile::open(&wv).unwrap().config();
    assert_ne!(config.flags & CONFIG_HYBRID_FLAG, 0);
    assert_ne!(config.flags & CONFIG_DYNAMIC_SHAPING, 0);
}

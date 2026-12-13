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

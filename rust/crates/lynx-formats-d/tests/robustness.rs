//! Deterministic byte-mutation robustness for the sample readers.
//!
//! Arbitrary, truncated and mutated inputs must never panic. The same bytes must decode the
//! same way twice: no reader may depend on hidden state. Generators are bounded (fixed seeds,
//! capped lengths, capped iterations), so the run is short and reproducible.

use lynx_formats_d::{aiff, ncw, ncw_format, wav, DecodedAudio};

fn lcg(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *seed >> 11
}

fn wav_fixture() -> Vec<u8> {
    include_bytes!("fixtures/tone.wav").to_vec()
}

fn aiff_fixture() -> Vec<u8> {
    include_bytes!("fixtures/tone.aiff").to_vec()
}

/// A minimal valid NCW: one 512-frame mono 16-bit block of zero deltas.
fn ncw_fixture() -> Vec<u8> {
    let mut f = vec![0u8; 120];
    f[..8].copy_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
    f[8..10].copy_from_slice(&1u16.to_le_bytes()); // channels
    f[10..12].copy_from_slice(&16u16.to_le_bytes()); // bits
    f[12..16].copy_from_slice(&48000u32.to_le_bytes()); // rate
    f[16..20].copy_from_slice(&512u32.to_le_bytes()); // frames
    f[20..24].copy_from_slice(&120u32.to_le_bytes()); // block table
    f[24..28].copy_from_slice(&128u32.to_le_bytes()); // data
    f[28..32].copy_from_slice(&144u32.to_le_bytes()); // data size
    f.extend_from_slice(&0u32.to_le_bytes()); // block 0 starts at 0
    f.extend_from_slice(&144u32.to_le_bytes()); // sentinel
    f.extend_from_slice(&0x3E9A_0C16u32.to_le_bytes()); // sub-block signature
    f.extend_from_slice(&0u32.to_le_bytes()); // base
    f.extend_from_slice(&2u16.to_le_bytes()); // width
    f.extend_from_slice(&0u16.to_le_bytes()); // flags
    f.extend_from_slice(&0u32.to_le_bytes()); // reserved
    f.extend_from_slice(&[0u8; 128]); // 512 two-bit deltas
    f
}

/// An audio result reduced to exact bits, so NaN payloads compare equal.
type AudioBits = Option<(u64, u16, bool, Vec<Vec<u32>>)>;

fn audio_bits(a: &Option<DecodedAudio>) -> AudioBits {
    a.as_ref().map(|a| {
        (
            a.sample_rate.to_bits(),
            a.bits_per_sample,
            a.uses_floating_point_data,
            a.channels.iter().map(|c| c.iter().map(|v| v.to_bits()).collect()).collect(),
        )
    })
}

fn check_wav(v: &[u8]) {
    let first = wav::decode(v);
    assert_eq!(audio_bits(&first), audio_bits(&wav::decode(v)), "wav decode not idempotent ({} bytes)", v.len());
    // the smpl chunk walk must be equally safe on any input
    let _ = wav::decode_smpl_loop(v, 1000);
}

fn check_aiff(v: &[u8]) {
    let first = aiff::decode(v);
    assert_eq!(audio_bits(&first), audio_bits(&aiff::decode(v)), "aiff decode not idempotent ({} bytes)", v.len());
}

type NcwBits = (i32, i32, bool, u64, i64, String, Vec<Vec<u32>>);

fn ncw_bits(d: &ncw::Decoded) -> NcwBits {
    (
        d.info.channels,
        d.info.bits,
        d.info.is_float,
        d.info.sample_rate.to_bits(),
        d.info.frames,
        d.error.clone(),
        d.channels.iter().map(|c| c.iter().map(|v| v.to_bits()).collect()).collect(),
    )
}

fn check_ncw(v: &[u8]) {
    let first = ncw::decode(v);
    assert_eq!(ncw_bits(&first), ncw_bits(&ncw::decode(v)), "ncw decode not idempotent ({} bytes)", v.len());
    let _ = ncw_format::decode(v);
    let mut e1 = String::new();
    let mut e2 = String::new();
    let w1 = ncw::to_wav(v, &mut e1);
    let w2 = ncw::to_wav(v, &mut e2);
    assert_eq!((w1, e1), (w2, e2), "ncw to_wav not idempotent ({} bytes)", v.len());
}

/// Feeds arbitrary bytes, then every bounded truncation, then mutations of a valid file.
fn exercise(name: &str, base: &[u8], seed: u64, check: fn(&[u8])) {
    let mut rng = seed;
    // 1. Arbitrary bytes, including all-zero, all-ones and a matching signature.
    let arbitrary = |v: Vec<u8>| {
        let r = std::panic::catch_unwind(|| check(&v));
        assert!(r.is_ok(), "{name} panicked on arbitrary input: {v:02X?}");
    };
    arbitrary(vec![0u8; 200]);
    arbitrary(vec![0xFFu8; 200]);
    for i in 0..150 {
        let len = (lcg(&mut rng) % 257) as usize;
        let mut v: Vec<u8> = (0..len).map(|_| lcg(&mut rng) as u8).collect();
        // Half the cases start like a real file, to reach the chunk walk.
        if i % 2 == 0 && len >= 12 {
            v[..12].copy_from_slice(&base[..12]);
        }
        arbitrary(v);
    }
    // 2. Truncations: the first 256 prefixes, every 97th byte after, and the last byte.
    let mut cuts: Vec<usize> = (0..=256.min(base.len())).collect();
    cuts.extend((256..base.len()).step_by(97));
    cuts.push(base.len().saturating_sub(1));
    for cut in cuts {
        let v = &base[..cut];
        let r = std::panic::catch_unwind(|| check(v));
        assert!(r.is_ok(), "{name} panicked on a {cut}-byte truncation");
    }
    // 3. Mutations: 1..=8 byte writes, mostly inside the header.
    for _ in 0..300 {
        let mut v = base.to_vec();
        if v.is_empty() {
            break;
        }
        let n = 1 + (lcg(&mut rng) % 8) as usize;
        for _ in 0..n {
            let region = if lcg(&mut rng) % 4 != 0 { 128.min(v.len()) } else { v.len() };
            let at = (lcg(&mut rng) as usize) % region;
            v[at] = lcg(&mut rng) as u8;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&v)));
        assert!(r.is_ok(), "{name} panicked on a mutated input");
    }
}

#[test]
fn wav_reader_survives_arbitrary_truncated_and_mutated_bytes() {
    exercise("wav", &wav_fixture(), 0x5EED_0001, check_wav);
}

#[test]
fn aiff_reader_survives_arbitrary_truncated_and_mutated_bytes() {
    exercise("aiff", &aiff_fixture(), 0x5EED_0002, check_aiff);
}

#[test]
fn ncw_reader_survives_arbitrary_truncated_and_mutated_bytes() {
    exercise("ncw", &ncw_fixture(), 0x5EED_0003, check_ncw);
}

//! Content sharing hash. Port of `src/core/ContentShare.h`: the same audio loaded twice from two files
//! (a kit copied into the project folder and still in the library, two sound banks that are byte copies) is kept
//! once. A 64-bit content hash finds the candidates; the caller compares the content itself before sharing, so a
//! collision never shares the wrong data. Any thread; no allocation.

use std::sync::OnceLock;

/// The default seed (the C++ `hashBytes` default).
pub const DEFAULT_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// On unless the environment says `LYNX_CONTENT_SHARE=0` (read once, as in the C++).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var_os("LYNX_CONTENT_SHARE") {
        None => true,
        Some(e) => !e.to_string_lossy().bytes().next().is_some_and(|b| b == b'0'),
    })
}

fn mix(a: u64, b: u64) -> u64 {
    let a = a.wrapping_mul(b);
    a ^ (a >> 29)
}

/// Multiply-xorshift mixing over 8-byte words (a fingerprint, not a cryptographic hash; portable, no 128-bit
/// arithmetic): a few GB/s, so a minute of stereo float audio (21 MB) costs a few ms once at load.
pub fn hash_bytes(data: &[u8], seed: u64) -> u64 {
    let size = data.len() as u64;
    let mut h = seed ^ size.wrapping_mul(0xA076_1D64_78BD_642F);
    let mut words = data.chunks_exact(8);
    for w in &mut words {
        h = mix(h ^ u64::from_le_bytes(w.try_into().unwrap()), 0xE703_7ED1_A0B4_28DB);
    }
    let mut tail = [0u8; 8];
    tail[..words.remainder().len()].copy_from_slice(words.remainder());
    mix(h ^ u64::from_le_bytes(tail), 0x8EBC_6AF0_9C88_C6E3) ^ size
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from the C++ `contentshare::hashBytes` (compiled from ContentShare.h).
    #[test]
    fn hash_bytes_matches_the_cpp_vectors() {
        assert_eq!(hash_bytes(&[], DEFAULT_SEED), 0xda14_70c8_e28f_c2ee);
        assert_eq!(hash_bytes(b"a", DEFAULT_SEED), 0x32d6_b592_07fd_562c);
        assert_eq!(hash_bytes(b"hello\0\0\0", DEFAULT_SEED), 0xf1fa_75dc_47bb_9d89);
        assert_eq!(hash_bytes(b"123456789", DEFAULT_SEED), 0xce5b_e320_67a0_c8d5);
        let seq16: Vec<u8> = (0..16).collect();
        assert_eq!(hash_bytes(&seq16, DEFAULT_SEED), 0x33f5_49b5_f18b_7a65);
        assert_eq!(hash_bytes(&seq16, 0xC2B2_AE3D_27D4_EB4F), 0x9f40_ecaf_4997_dfe1);
        assert_eq!(hash_bytes(&[0xFF; 20], DEFAULT_SEED), 0x7ca4_f354_6470_71df);
        // chained, as `contentPrint` does (left samples, then the empty right channel)
        let left: Vec<u8> = [0.0f32, 1.0, -1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(hash_bytes(&[], hash_bytes(&left, DEFAULT_SEED)), 0xe89f_b62f_b03b_2928);
        // and on unless LYNX_CONTENT_SHARE starts with '0' (unset in the test runner)
        assert_eq!(enabled(), std::env::var_os("LYNX_CONTENT_SHARE").is_none_or(|e| !e.to_string_lossy().starts_with('0')));
    }
}

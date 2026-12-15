//! Finds a block of an installation's data file wherever a build put it (round 190rh): the source holds the block's
//! length, a 64-bit hash (FNV-1a) of its first 32 bytes and its SHA-256, never the data. Only an exact match of the
//! whole block counts. Port of `core/DataLocator.h`.

use crate::sha256::sha256_hex;

pub struct DataBlock {
    pub anchor: u64,
    pub length: usize,
    pub sha256: &'static str,
}

// The offset of the block in `b` (2-byte aligned), or −1.
pub fn locate_block(b: &[u8], block: &DataBlock) -> i64 {
    if b.len() < block.length || block.length < 32 {
        return -1;
    }
    let mut at = 0usize;
    while at + block.length <= b.len() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for k in 0..32 {
            h = (h ^ b[at + k] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        if h == block.anchor && sha256_hex(&b[at..at + block.length]) == block.sha256 {
            return at as i64;
        }
        at += 2;
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor_of(first32: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &byte in &first32[..32] {
            h = (h ^ byte as u64).wrapping_mul(0x100000001b3);
        }
        h
    }

    fn block_for(data: &[u8]) -> (DataBlock, String) {
        let sha = sha256_hex(data);
        (
            DataBlock { anchor: anchor_of(data), length: data.len(), sha256: Box::leak(sha.clone().into_boxed_str()) },
            sha,
        )
    }

    #[test]
    fn finds_the_block_at_a_two_byte_aligned_offset() {
        // The block the Kepler.cpp / Slayer.cpp shape uses: anchored on its first 32 bytes, checked whole.
        let mut block_data = vec![7u8; 64];
        for (i, byte) in block_data.iter_mut().enumerate() {
            *byte = (i as u32 * 31 + 5) as u8;
        }
        let (blk, _) = block_for(&block_data);
        let mut b = vec![0u8; 300];
        b[128..128 + block_data.len()].copy_from_slice(&block_data);
        assert_eq!(locate_block(&b, &blk), 128);
        // an odd offset is never probed (the C++ steps by 2 from 0)
        let mut odd = vec![0u8; 300];
        odd[129..129 + block_data.len()].copy_from_slice(&block_data);
        assert_eq!(locate_block(&odd, &blk), -1);
        // absent, and a buffer shorter than the block
        assert_eq!(locate_block(&vec![0u8; 300], &blk), -1);
        assert_eq!(locate_block(&block_data[..63], &blk), -1);
    }

    #[test]
    fn an_anchor_hit_with_the_wrong_rest_is_skipped() {
        // Only an exact match of the whole block counts: a decoy sharing the first 32 bytes
        // (hence the anchor) but differing afterwards must not stop the search.
        let mut block_data = vec![3u8; 48];
        for (i, byte) in block_data.iter_mut().enumerate() {
            *byte = (i as u32 * 17 + 1) as u8;
        }
        let (blk, _) = block_for(&block_data);
        let mut b = vec![0u8; 400];
        let mut decoy = block_data.clone();
        decoy[40] ^= 0xff;
        b[16..16 + decoy.len()].copy_from_slice(&decoy);
        b[200..200 + block_data.len()].copy_from_slice(&block_data);
        assert_eq!(locate_block(&b, &blk), 200);
        // and a wrong anchor never matches even with the right SHA-256 in the block row
        let wrong = DataBlock { anchor: blk.anchor ^ 1, length: blk.length, sha256: blk.sha256 };
        assert_eq!(locate_block(&b, &wrong), -1);
    }

    #[test]
    fn blocks_shorter_than_the_anchor_are_rejected() {
        let short = vec![9u8; 31];
        let blk = DataBlock { anchor: 0xcbf29ce484222325, length: 31, sha256: "whatever" };
        assert_eq!(locate_block(&short, &blk), -1);
        // exactly 32 is the shortest that can be located
        let exact: Vec<u8> = (0..32u32).map(|i| i as u8).collect();
        let (blk32, _) = block_for(&exact);
        let mut b = vec![0u8; 64];
        b[32..64].copy_from_slice(&exact);
        assert_eq!(locate_block(&b, &blk32), 32);
    }
}

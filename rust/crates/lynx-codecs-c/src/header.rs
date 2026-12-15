//! WavPack block header parsing and block verification (`wavpack.h`,
//! `read_next_header` and `WavpackVerifySingleBlock` from `open_utils.c`).

#![allow(dead_code)]

pub const MIN_STREAM_VERS: u16 = 0x402;
pub const MAX_STREAM_VERS: u16 = 0x410;

// header flags (`wavpack.h`)
pub const BYTES_STORED: u32 = 3;
pub const MONO_FLAG: u32 = 4;
pub const HYBRID_FLAG: u32 = 8;
pub const JOINT_STEREO: u32 = 0x10;
pub const CROSS_DECORR: u32 = 0x20;
pub const HYBRID_SHAPE: u32 = 0x40;
pub const FLOAT_DATA: u32 = 0x80;
pub const INT32_DATA: u32 = 0x100;
pub const HYBRID_BITRATE: u32 = 0x200;
pub const HYBRID_BALANCE: u32 = 0x400;
pub const INITIAL_BLOCK: u32 = 0x800;
pub const FINAL_BLOCK: u32 = 0x1000;
pub const SHIFT_LSB: u32 = 13;
pub const SHIFT_MASK: u32 = 0x1f << SHIFT_LSB;
pub const MAG_LSB: u32 = 18;
pub const MAG_MASK: u32 = 0x1f << MAG_LSB;
pub const SRATE_LSB: u32 = 23;
pub const SRATE_MASK: u32 = 0xf << SRATE_LSB;
pub const FALSE_STEREO: u32 = 0x4000_0000;
pub const NEW_SHAPING: u32 = 0x2000_0000;
pub const MONO_DATA: u32 = MONO_FLAG | FALSE_STEREO;
pub const HAS_CHECKSUM: u32 = 0x1000_0000;
pub const DSD_FLAG: u32 = 0x8000_0000;
pub const UNKNOWN_FLAGS: u32 = 0;

// metadata ids (`wavpack.h`)
pub const ID_UNIQUE: u8 = 0x3f;
pub const ID_OPTIONAL_DATA: u8 = 0x20;
pub const ID_ODD_SIZE: u8 = 0x40;
pub const ID_LARGE: u8 = 0x80;

pub const ID_DUMMY: u8 = 0x0;
pub const ID_DECORR_TERMS: u8 = 0x2;
pub const ID_DECORR_WEIGHTS: u8 = 0x3;
pub const ID_DECORR_SAMPLES: u8 = 0x4;
pub const ID_ENTROPY_VARS: u8 = 0x5;
pub const ID_HYBRID_PROFILE: u8 = 0x6;
pub const ID_SHAPING_WEIGHTS: u8 = 0x7;
pub const ID_FLOAT_INFO: u8 = 0x8;
pub const ID_INT32_INFO: u8 = 0x9;
pub const ID_WV_BITSTREAM: u8 = 0xa;
pub const ID_WVC_BITSTREAM: u8 = 0xb;
pub const ID_WVX_BITSTREAM: u8 = 0xc;
pub const ID_CHANNEL_INFO: u8 = 0xd;
pub const ID_DSD_BLOCK: u8 = 0xe;
pub const ID_RIFF_HEADER: u8 = ID_OPTIONAL_DATA | 0x1;
pub const ID_RIFF_TRAILER: u8 = ID_OPTIONAL_DATA | 0x2;
pub const ID_ALT_HEADER: u8 = ID_OPTIONAL_DATA | 0x3;
pub const ID_ALT_TRAILER: u8 = ID_OPTIONAL_DATA | 0x4;
pub const ID_CONFIG_BLOCK: u8 = ID_OPTIONAL_DATA | 0x5;
pub const ID_MD5_CHECKSUM: u8 = ID_OPTIONAL_DATA | 0x6;
pub const ID_SAMPLE_RATE: u8 = ID_OPTIONAL_DATA | 0x7;
pub const ID_ALT_EXTENSION: u8 = ID_OPTIONAL_DATA | 0x8;
pub const ID_ALT_MD5_CHECKSUM: u8 = ID_OPTIONAL_DATA | 0x9;
pub const ID_NEW_CONFIG_BLOCK: u8 = ID_OPTIONAL_DATA | 0xa;
pub const ID_CHANNEL_IDENTITIES: u8 = ID_OPTIONAL_DATA | 0xb;
pub const ID_WVX_NEW_BITSTREAM: u8 = ID_OPTIONAL_DATA | ID_WVX_BITSTREAM;
pub const ID_BLOCK_CHECKSUM: u8 = ID_OPTIONAL_DATA | 0xf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub ck_size: u32,
    pub version: u16,
    pub block_index_u8: u8,
    pub total_samples_u8: u8,
    pub total_samples: u32,
    pub block_index: u32,
    pub block_samples: u32,
    pub flags: u32,
    pub crc: u32,
}

impl Header {
    pub fn block_index(&self) -> i64 {
        self.block_index as i64 + ((self.block_index_u8 as i64) << 32)
    }

    pub fn set_block_index(&mut self, value: i64) {
        self.block_index = value as u32;
        self.block_index_u8 = (value >> 32) as u8;
    }

    pub fn total_samples(&self) -> i64 {
        if self.total_samples == u32::MAX {
            -1
        } else {
            self.total_samples as i64 + ((self.total_samples_u8 as i64) << 32)
                - self.total_samples_u8 as i64
        }
    }

    pub fn parse(buf: &[u8]) -> Option<Header> {
        if buf.len() < 32 || &buf[0..4] != b"wvpk" {
            return None;
        }
        let ck_size = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let version = u16::from_le_bytes([buf[8], buf[9]]);
        let block_index_u8 = buf[10];
        let total_samples_u8 = buf[11];
        let total_samples = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
        let block_index = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
        let block_samples = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        let flags = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]);
        let crc = u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]);
        Some(Header {
            ck_size,
            version,
            block_index_u8,
            total_samples_u8,
            total_samples,
            block_index,
            block_samples,
            flags,
            crc,
        })
    }
}

/// Scan forward from `start` for a valid WavPack header. Returns the header and
/// the number of bytes skipped before it (`read_next_header`).
pub fn read_next_header(data: &[u8], start: usize) -> Option<(Header, usize)> {
    let mut pos = start;
    while pos + 32 <= data.len() {
        if data[pos] == b'w'
            && data[pos + 1] == b'v'
            && data[pos + 2] == b'p'
            && data[pos + 3] == b'k'
        {
            let b = &data[pos..pos + 32];
            let ck_size = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            let version = u16::from_le_bytes([b[8], b[9]]);
            let block_samples = u32::from_le_bytes([b[20], b[21], b[22], b[23]]);
            let valid = ck_size & 1 == 0
                && (ck_size >> 16) < 16
                && ck_size >= 24
                && version >= MIN_STREAM_VERS
                && version <= MAX_STREAM_VERS
                && (block_samples >> 16) < 3;
            if valid {
                if let Some(h) = Header::parse(b) {
                    return Some((h, pos - start));
                }
            }
        }
        pos += 1;
        if pos - start > 1024 * 1024 {
            return None;
        }
    }
    None
}

/// `WavpackVerifySingleBlock`: check metadata framing and, when requested, the
/// block checksum. `block` must contain the complete raw block including the
/// 32-byte little-endian header.
pub fn verify_single_block(block: &[u8], hdr: &Header, verify_checksum: bool) -> bool {
    if block.len() < 32 || &block[0..4] != b"wvpk" || hdr.ck_size.wrapping_add(8) < 32 {
        return false;
    }
    if hdr.ck_size as usize + 8 > block.len() {
        return false;
    }

    // Guard above ensures ck_size >= 24; add before subtracting so small
    // (mutated) sizes cannot underflow.
    let mut bcount = hdr.ck_size as usize + 8 - 32;
    let mut dp = 32usize;
    let mut checksum_passed = 0u32;

    while bcount >= 2 {
        if dp + 2 > block.len() {
            return false;
        }
        let meta_id = block[dp];
        let mut c1 = block[dp + 1];
        dp += 2;
        let mut meta_bc = (c1 as usize) << 1;
        bcount -= 2;

        if meta_id & ID_LARGE != 0 {
            if bcount < 2 || dp + 2 > block.len() {
                return false;
            }
            c1 = block[dp];
            let c2 = block[dp + 1];
            dp += 2;
            meta_bc += ((c1 as usize) << 9) + ((c2 as usize) << 17);
            bcount -= 2;
        }

        if bcount < meta_bc || dp.checked_add(meta_bc).map_or(true, |end| end > block.len()) {
            return false;
        }

        if verify_checksum && (meta_id & ID_UNIQUE) == ID_BLOCK_CHECKSUM {
            if meta_id & ID_ODD_SIZE != 0 || meta_bc < 2 || meta_bc > 4 {
                return false;
            }
            // checksum over the 16-bit little-endian words preceding this metadata
            let wcount = (dp - 2) >> 1;
            let mut csum = u32::MAX;
            for w in 0..wcount {
                let word = u16::from_le_bytes([block[w * 2], block[w * 2 + 1]]) as u32;
                csum = csum.wrapping_mul(3).wrapping_add(word);
            }
            if meta_bc == 4 {
                let stored = u32::from_le_bytes([
                    block[dp],
                    block[dp + 1],
                    block[dp + 2],
                    block[dp + 3],
                ]);
                if stored != csum {
                    return false;
                }
            } else {
                csum ^= csum >> 16;
                let stored = u16::from_le_bytes([block[dp], block[dp + 1]]) as u32;
                if stored != (csum & 0xffff) {
                    return false;
                }
            }
            checksum_passed += 1;
        }

        bcount -= meta_bc;
        dp += meta_bc;
    }

    bcount == 0 && (!verify_checksum || hdr.flags & HAS_CHECKSUM == 0 || checksum_passed != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip_fields() {
        let mut buf = [0u8; 32];
        buf[0..4].copy_from_slice(b"wvpk");
        buf[4..8].copy_from_slice(&40u32.to_le_bytes());
        buf[8..10].copy_from_slice(&0x410u16.to_le_bytes());
        buf[20..24].copy_from_slice(&1024u32.to_le_bytes());
        buf[24..28].copy_from_slice(&(MONO_FLAG | INITIAL_BLOCK | FINAL_BLOCK).to_le_bytes());
        let h = Header::parse(&buf).unwrap();
        assert_eq!(h.ck_size, 40);
        assert_eq!(h.version, 0x410);
        assert_eq!(h.block_samples, 1024);
        assert_eq!(h.flags & MONO_FLAG, MONO_FLAG);
    }

    #[test]
    fn header_index_is_40_bits() {
        let mut h = Header::default();
        h.set_block_index(0x12_3456_789a);
        assert_eq!(h.block_index(), 0x12_3456_789a);
    }

    #[test]
    fn verify_small_ck_size_does_not_underflow() {
        // Regression: ck_size in 24..32 made `ck_size - 32 + 8` underflow.
        let mut buf = [0u8; 40];
        buf[0..4].copy_from_slice(b"wvpk");
        for ck in 24..32u32 {
            let mut hdr = Header::default();
            hdr.ck_size = ck;
            assert_eq!(verify_single_block(&buf, &hdr, true), ck % 2 == 0, "ck={ck}");
        }
        let mut hdr = Header::default();
        hdr.ck_size = 23;
        assert!(!verify_single_block(&buf, &hdr, true), "ck=23 must be rejected");
    }

    #[test]
    fn garbage_has_no_header() {
        assert!(read_next_header(b"not a wavpack file at all......", 0).is_none());
    }
}

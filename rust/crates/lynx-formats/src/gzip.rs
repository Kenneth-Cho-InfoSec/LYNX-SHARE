//! Port of src/core/Gzip.cpp: CRC-32 and gzip (de)compression.

use crate::inflate::inflate_zlib;

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (n, slot) in t.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    t
}

fn le32(p: &[u8]) -> u32 {
    p[0] as u32 | ((p[1] as u32) << 8) | ((p[2] as u32) << 16) | ((p[3] as u32) << 24)
}

pub fn crc32(data: &[u8], crc: u32) -> u32 {
    let t = crc_table();
    let mut crc = !crc;
    for &b in data {
        crc = t[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

pub fn is_gzip(data: &[u8]) -> bool {
    data.len() >= 18 && data[0] == 0x1F && data[1] == 0x8B && data[2] == 8
}

pub fn decompress(data: &[u8], max_size: usize) -> Option<Vec<u8>> {
    if !is_gzip(data) {
        return None;
    }
    let flags = data[3];
    let mut pos = 10usize;
    if flags & 4 != 0 {
        // FEXTRA
        if pos + 2 > data.len() {
            return None;
        }
        pos += 2 + (data[pos] as usize | ((data[pos + 1] as usize) << 8));
    }
    for bit in [8u8, 16] {
        // FNAME, FCOMMENT: zero-terminated
        if flags & bit != 0 {
            while pos < data.len() && data[pos] != 0 {
                pos += 1;
            }
            pos += 1;
        }
    }
    if flags & 2 != 0 {
        // FHCRC
        pos += 2;
    }
    if pos + 8 > data.len() {
        return None;
    }
    let out = inflate_zlib(&data[pos..data.len() - 8], true, max_size)?;
    // the trailer follows the DEFLATE stream; its exact place is unknown to inflateZlib, so check it against the
    // file's last 8 bytes (single-member files, which is what DAWs write)
    let tail = &data[data.len() - 8..];
    if le32(&tail[4..]) != out.len() as u32 || le32(tail) != crc32(&out, 0) {
        return None;
    }
    Some(out)
}

pub fn compress_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];
    out.reserve(data.len() + data.len() / 65535 * 5 + 32);
    let mut pos = 0usize;
    loop {
        let len = std::cmp::min(65535, data.len() - pos);
        let last = pos + len >= data.len();
        out.push(if last { 1 } else { 0 });
        out.push((len & 0xFF) as u8);
        out.push((len >> 8) as u8);
        out.push((!len & 0xFF) as u8);
        out.push(((!len >> 8) & 0xFF) as u8);
        out.extend_from_slice(&data[pos..pos + len]);
        pos += len;
        if pos >= data.len() {
            break;
        }
    }
    let crc = crc32(data, 0);
    for k in 0..4 {
        out.push((crc >> (8 * k)) as u8);
    }
    for k in 0..4 {
        out.push(((data.len() as u32) >> (8 * k)) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789", 0), 0xCBF4_3926);
    }

    #[test]
    fn stored_round_trip() {
        let mut text = vec![0u8; 200000];
        for (i, b) in text.iter_mut().enumerate() {
            *b = b'a' + ((i * 7919) % 26) as u8;
        }
        let packed = compress_stored(&text);
        assert!(is_gzip(&packed));
        assert!(!is_gzip(&text));
        assert_eq!(decompress(&packed, usize::MAX).unwrap(), text);

        let mut broken = packed.clone();
        let mid = broken.len() / 2;
        broken[mid] ^= 0x55; // inside a stored block: the CRC catches it
        assert!(decompress(&broken, usize::MAX).is_none());
    }

    #[test]
    fn rejects_non_gzip() {
        assert!(decompress(b"not gzip at all, no", usize::MAX).is_none());
    }
}

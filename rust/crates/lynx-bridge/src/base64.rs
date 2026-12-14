//! Base64, as `juce::MemoryBlock::toBase64Encoding` / `fromBase64Encoding` use it for plugin state.
//! Standard alphabet, `=` padding.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

fn value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a' + 26) as u32),
        b'0'..=b'9' => Some((c - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n = 0u32;
        for (i, b) in chunk.iter().enumerate() {
            let v = if *b == b'=' {
                if i < 4 - pad {
                    return None;
                }
                0
            } else {
                value(*b)?
            };
            n = (n << 6) | v;
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 4648's vectors
    #[test]
    fn rfc4648_round_trips() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(plain.as_bytes()), encoded);
            assert_eq!(decode(encoded).unwrap(), plain.as_bytes());
        }
    }

    #[test]
    fn every_byte_round_trips() {
        let data: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&data)).unwrap(), data);
    }

    #[test]
    fn invalid_text_is_refused() {
        assert_eq!(decode("Zg="), None); // not a multiple of four
        assert_eq!(decode("Z!=="), None);
        assert_eq!(decode("===="), None);
        assert_eq!(decode("Zg==Zg=="), Some(b"ff".to_vec()));
    }

    // JUCE MemoryBlock base64: whitespace is ignored, and arbitrary bytes round-trip.
    #[test]
    fn whitespace_is_ignored_and_random_bytes_round_trip() {
        assert_eq!(decode("Z m 9 v\nYg==\r\n").unwrap(), b"foob".to_vec());
        let mut rng = crate::test_support::Rng::new(0xBA5E_64);
        for len in 0..128usize {
            let data: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
            let encoded = encode(&data);
            assert_eq!(encoded.len() % 4, 0);
            assert!(encoded.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'='));
            assert_eq!(decode(&encoded).as_deref(), Some(data.as_slice()));
        }
    }

    #[test]
    fn arbitrary_text_never_panics_and_bad_decode_stays_none() {
        let mut rng = crate::test_support::Rng::new(0x0BAD_64);
        for _ in 0..400 {
            let len = rng.below(64);
            let text: String = (0..len)
                .map(|_| (rng.below(96) as u8 + 32) as char)
                .collect();
            let _ = decode(&text); // no panic
        }
        assert_eq!(decode("A==="), None); // impossible padding
        assert_eq!(decode("Zm8=A"), None); // pad not at end
    }
}

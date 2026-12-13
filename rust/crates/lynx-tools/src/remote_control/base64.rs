//! Strict standard-base64 encode/decode (matches `base64.b64decode(..., validate=True)`).

#[cfg(test)]
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[cfg(test)]
pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err("Invalid base64 length".into());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let groups = bytes.len() / 4;
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == groups;
        let padding = chunk.iter().filter(|&&b| b == b'=').count();
        if padding > 0 {
            if !last || padding > 2 {
                return Err("Invalid base64 padding".into());
            }
            for (position, &byte) in chunk.iter().enumerate() {
                let expected_padding = position >= 4 - padding;
                if (byte == b'=') != expected_padding {
                    return Err("Invalid base64 padding".into());
                }
            }
        }
        let v0 = value(chunk[0]).ok_or("Invalid base64 character")?;
        let v1 = value(chunk[1]).ok_or("Invalid base64 character")?;
        let v2 = if chunk[2] == b'=' {
            0
        } else {
            value(chunk[2]).ok_or("Invalid base64 character")?
        };
        let v3 = if chunk[3] == b'=' {
            0
        } else {
            value(chunk[3]).ok_or("Invalid base64 character")?
        };
        out.push((v0 << 2) | (v1 >> 4));
        if chunk[2] != b'=' {
            out.push((v1 << 4) | (v2 >> 2));
        }
        if chunk[3] != b'=' {
            out.push((v2 << 6) | v3);
        }
    }
    Ok(out)
}

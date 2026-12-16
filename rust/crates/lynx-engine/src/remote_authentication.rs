//! Port of `src/engine/RemoteAuthentication.h`: HMAC-SHA256 proofs for the remote-control
//! handshake, on lynx-core's SHA-256 (`core/Sha256.h` port).

use lynx_core::sha256::{sha256_hex, Sha256Stream};

/// Decode 32 bytes from 64 hex characters, exactly as the C++ `digestBytes` (which is only
/// ever called on the lowercase hex its own SHA-256 produced).
pub fn digest_bytes(hex: &[u8]) -> [u8; 32] {
    fn nibble(c: u8) -> u8 {
        if c <= b'9' {
            c.wrapping_sub(b'0')
        } else {
            c.wrapping_sub(b'a').wrapping_add(10)
        }
    }
    let mut result = [0u8; 32];
    for (i, out) in result.iter_mut().enumerate() {
        *out = (nibble(hex[2 * i]) << 4) | nibble(hex[2 * i + 1]);
    }
    result
}

/// HMAC-SHA256 (RFC 2104) over the C++ construction: an over-block key is first hashed.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> String {
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        let digest = digest_bytes(sha256_hex(key).as_bytes());
        block[..digest.len()].copy_from_slice(&digest);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let (mut inner_pad, mut outer_pad) = ([0u8; 64], [0u8; 64]);
    for i in 0..block.len() {
        inner_pad[i] = block[i] ^ 0x36;
        outer_pad[i] = block[i] ^ 0x5c;
    }
    let mut inner = Sha256Stream::new();
    inner.update(&inner_pad);
    inner.update(message);
    let digest = digest_bytes(inner.hex().as_bytes());
    let mut outer = Sha256Stream::new();
    outer.update(&outer_pad);
    outer.update(&digest);
    outer.hex()
}

/// Whether `value` is exactly `size` lowercase hex characters.
pub fn is_lower_hex(value: &[u8], size: usize) -> bool {
    value.len() == size
        && value.iter().all(|&c| (b'0'..=b'9').contains(&c) || (b'a'..=b'f').contains(&c))
}

/// Constant-time equality for same-length inputs (a length mismatch is rejected at once,
/// as in the C++).
pub fn constant_time_equal(supplied: &[u8], expected: &[u8]) -> bool {
    if supplied.len() != expected.len() {
        return false;
    }
    let mut difference = 0u32;
    for i in 0..expected.len() {
        difference |= supplied[i] as u32 ^ expected[i] as u32;
    }
    difference == 0
}

/// The handshake proof: HMAC of the `lynx-control/1` transcript binding role and both nonces.
pub fn proof(token: &[u8], role: &[u8], client_nonce: &[u8], server_nonce: &[u8]) -> String {
    let mut message = Vec::with_capacity(16 + role.len() + client_nonce.len() + server_nonce.len() + 3);
    message.extend_from_slice(b"lynx-control/1\n");
    message.extend_from_slice(role);
    message.push(b'\n');
    message.extend_from_slice(client_nonce);
    message.push(b'\n');
    message.extend_from_slice(server_nonce);
    hmac_sha256(token, &message)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `authentication` from tests/RemoteInstrumentEditsTests.cpp.
    #[test]
    fn hmac_and_proofs_match_cpp() {
        // RFC 4231 cases 1, 2, 3 and 6 include binary keys/data and a key
        // longer than SHA-256's block, independently checking the HMAC construction.
        assert_eq!(hmac_sha256(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7", "RFC 4231 HMAC case 1 failed");
        assert_eq!(hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843", "RFC 4231 HMAC case 2 failed");
        assert_eq!(hmac_sha256(&[0xaa; 20], &[0xdd; 50]),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe", "RFC 4231 HMAC case 3 failed");
        assert_eq!(hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54", "RFC 4231 HMAC long-key case failed");
        let key = [b'a'; 64];
        let client = b"0123456789abcdef0123456789abcdef";
        let server = b"fedcba9876543210fedcba9876543210";
        let server_proof = proof(&key, b"server", client, server);
        let client_proof = proof(&key, b"client", client, server);
        // Independent Python hashlib/hmac vectors pin the ASCII token key and transcript.
        assert_eq!(server_proof, "8dc31853f158358575e3b58b554d2bd73d555325a891b29c7bc5de90c3b4077a", "server proof transcript changed");
        assert_eq!(client_proof, "2626f47afd5c951ff3c7147d1aed38a9443f7aedf728b2471db8acde57a2b12c", "client proof transcript changed");
        assert!(!constant_time_equal(server_proof.as_bytes(), client_proof.as_bytes()), "server proof could be reflected as client authentication");
        assert!(!constant_time_equal(client_proof.as_bytes(), proof(&key, b"client", client, &[b'0'; 32]).as_bytes()), "proof could be replayed for a fresh server nonce");
        assert!(!constant_time_equal(client_proof.as_bytes(), proof(&[b'b'; 64], b"client", client, server).as_bytes()), "wrong key proof authenticated");
        let mut changed = client_proof.clone().into_bytes();
        let last = changed.len() - 1;
        changed[last] = if changed[last] == b'0' { b'1' } else { b'0' };
        assert!(!constant_time_equal(&changed, client_proof.as_bytes()), "changed proof authenticated");
        assert!(constant_time_equal(client_proof.as_bytes(), client_proof.as_bytes()), "correct proof rejected");
        assert!(!constant_time_equal(b"short", client_proof.as_bytes()), "length mismatch accepted");
        assert!(is_lower_hex(client, 32) && !is_lower_hex(&[b'A'; 32], 32) && !is_lower_hex(b"0123456789abcdef0123456789abcdef0", 32),
            "nonce format validation failed");
        assert_eq!(digest_bytes(b"000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"), {
            let mut want = [0u8; 32];
            for (i, w) in want.iter_mut().enumerate() {
                *w = i as u8;
            }
            want
        });
    }
}

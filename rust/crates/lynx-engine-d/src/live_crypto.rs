//! The invite code, the session keys and frames, and the host's identity. Port of
//! `src/core/LiveCrypto.{h,cpp}`.
//!
//! The C++ uses Monocypher (Argon2id, BLAKE2b, XChaCha20-Poly1305, and EdDSA over
//! curve25519 with BLAKE2b). The Rust side uses the audited RustCrypto crates for the
//! first three. Monocypher's EdDSA is *not* RFC 8032 Ed25519 (it hashes with BLAKE2b
//! instead of SHA-512), so `ed25519-dalek` cannot check a Monocypher signature: the
//! identity here composes `curve25519-dalek`'s group and scalar arithmetic with
//! `blake2` exactly as Monocypher does. The cross-language vectors in the tests were
//! produced by the C++ implementation.

use argon2::{Algorithm, Argon2, Params, Version};
use blake2::digest::{consts::U32, KeyInit as _, Mac};
use blake2::{Blake2b, Blake2bMac, Digest};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use curve25519_dalek::scalar::Scalar;

/// The relay room (10 characters a-z 2-7) and the 80-bit secret (16 characters a-z 2-7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invite {
    pub room: String,
    pub secret: String,
}

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const MAGIC: u8 = 0x4C;
const VERSION: u8 = 1;
const AD: &[u8] = b"LYNX SHARE live session v1";
/// magic + version, nonce, MAC, sender + counter.
pub const OVERHEAD: usize = 2 + 24 + 16 + 16;

/// `LYNX-ABCDE-FGHIJ-KLMN-OPQR-STUV-WXYZ`; empty when the room is not 10 or the secret not 16
/// characters.
pub fn format_code(invite: &Invite) -> String {
    let room: Vec<u8> = invite.room.bytes().map(|b| b.to_ascii_uppercase()).collect();
    let secret: Vec<u8> = invite.secret.bytes().map(|b| b.to_ascii_uppercase()).collect();
    if room.len() != 10 || secret.len() != 16 {
        return String::new();
    }
    let mut out = Vec::with_capacity(36);
    out.extend_from_slice(b"LYNX-");
    out.extend_from_slice(&room[..5]);
    out.push(b'-');
    out.extend_from_slice(&room[5..]);
    out.push(b'-');
    for part in secret.chunks(4) {
        out.extend_from_slice(part);
        out.push(b'-');
    }
    out.pop();
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses a code (or a pasted link's `#CODE`): separators and case do not matter, and 0/1/8
/// typed for O/I/B are forgiven.
pub fn parse_code(text: &str) -> Option<Invite> {
    let from = match text.find('#') {
        Some(hash) => &text[hash + 1..],
        None => text,
    };
    let mut s = String::new();
    for c in from.chars() {
        let l = c.to_ascii_lowercase();
        match l {
            '0' => s.push('o'),
            '1' => s.push('i'),
            '8' => s.push('b'),
            'a'..='z' | '2'..='7' => s.push(l),
            '-' | ' ' | '\t' | '\n' | '\r' | '_' | '.' => {}
            _ => return None,
        }
    }
    if s.starts_with("lynx") && s.len() == 30 {
        s = s[4..].to_string();
    }
    if s.len() != 26 {
        return None;
    }
    Some(Invite { room: s[..10].to_string(), secret: s[10..].to_string() })
}

/// Lower-case hex digits.
pub fn to_hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for &b in data {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// Exactly `size` bytes from `2 * size` hex digits (either case), or `None`.
pub fn from_hex(hex: &str, size: usize) -> Option<Vec<u8>> {
    let bytes = hex.as_bytes();
    if bytes.len() != size * 2 {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(size);
    for pair in bytes.chunks(2) {
        out.push(nibble(pair[0])? << 4 | nibble(pair[1])?);
    }
    Some(out)
}

fn random_bytes(out: &mut [u8]) {
    getrandom::fill(out).expect("the OS random source");
}

/// 16 characters a-z 2-7 (80 bits) from the OS random source.
pub fn new_secret() -> String {
    let mut bytes = [0u8; 16];
    random_bytes(&mut bytes);
    bytes.iter().map(|b| ALPHABET[(b & 31) as usize] as char).collect()
}

/// The session key and the relay room token, both derived from the invite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub key: [u8; 32],
    pub relay_token: String,
}

fn blake2b_keyed32(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = Blake2bMac::<U32>::new_from_slice(key).expect("a key up to a BLAKE2b block");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

fn blake2b_512(parts: &[&[u8]]) -> [u8; 64] {
    let mut hasher = Blake2b::<blake2::digest::consts::U64>::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// Argon2id (8 MiB, 3 passes, 1 lane) over the secret with a fixed salt, then BLAKE2b-keyed
/// domains: the key is bound to the room, the relay token is not.
pub fn derive(invite: &Invite) -> Keys {
    const SALT: &[u8] = b"LYNX SHARE live session salt v1";
    let params = Params::new(8192, 3, 1, Some(32)).expect("the fixed Argon2id parameters");
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut master = [0u8; 32];
    argon2
        .hash_password_into(invite.secret.as_bytes(), SALT, &mut master)
        .expect("a 16-byte password and a 26-byte salt are in range");
    let key = blake2b_keyed32(&master, format!("session key:{}", invite.room).as_bytes());
    let token = blake2b_keyed32(&master, b"relay room token");
    master.fill(0);
    Keys { key, relay_token: to_hex(&token) }
}

/// One computer's sending side: frames sealed with the session key, numbered.
pub struct Sealer {
    key: [u8; 32],
    sender: u64,
    counter: u64,
}

impl Sealer {
    pub fn new(key: [u8; 32]) -> Self {
        let mut id = [0u8; 8];
        random_bytes(&mut id);
        Sealer { key, sender: u64::from_le_bytes(id), counter: 0 }
    }

    pub fn id(&self) -> u64 {
        self.sender
    }

    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        self.counter += 1;
        let mut inner = Vec::with_capacity(16 + plain.len());
        inner.extend_from_slice(&self.sender.to_le_bytes());
        inner.extend_from_slice(&self.counter.to_le_bytes());
        inner.extend_from_slice(plain);

        let mut out = vec![0u8; 2 + 24 + 16 + inner.len()];
        out[0] = MAGIC;
        out[1] = VERSION;
        random_bytes(&mut out[2..26]);
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let nonce = <&XNonce>::try_from(&out[2..26]).expect("a 24-byte nonce");
        let sealed = cipher
            .encrypt(nonce, Payload { msg: &inner, aad: AD })
            .expect("a frame in memory");
        // the C++ frame keeps the MAC before the ciphertext
        out[26..42].copy_from_slice(&sealed[inner.len()..]);
        out[42..].copy_from_slice(&sealed[..inner.len()]);
        inner.fill(0);
        out
    }
}

struct Seen {
    last: u64,   // highest counter
    window: u64, // bit k: counter last - 1 - k was seen
    order: u64,  // when this sender was first seen
}

/// The receiving side: a frame that was changed, made with another key or seen before is
/// refused.
pub struct Opener {
    key: [u8; 32],
    senders: std::collections::BTreeMap<u64, Seen>,
    senders_seen: u64,
}

impl Opener {
    pub const MAX_SENDERS: usize = 256;

    pub fn new(key: [u8; 32]) -> Self {
        Opener { key, senders: std::collections::BTreeMap::new(), senders_seen: 0 }
    }

    /// Round 190oh's anti-replay window: IPsec's, 64 counters below the highest seen.
    fn fresh(seen: &mut Seen, counter: u64) -> bool {
        if counter == 0 {
            return false; // counters start at 1
        }
        if counter > seen.last {
            let shift = counter - seen.last;
            if seen.last == 0 || shift > 64 {
                seen.window = 0;
            } else if shift == 64 {
                seen.window = 1 << 63; // only the old highest is still inside
            } else {
                seen.window = (seen.window << shift) | (1 << (shift - 1)); // the old highest is bit shift - 1
            }
            seen.last = counter;
            return true;
        }
        if counter == seen.last {
            return false;
        }
        let back = seen.last - counter; // bit back - 1
        if back > 64 {
            return false;
        }
        let bit = 1u64 << (back - 1);
        if seen.window & bit != 0 {
            return false;
        }
        seen.window |= bit;
        true
    }

    pub fn open(&mut self, frame: &[u8], sender_out: Option<&mut u64>) -> Option<Vec<u8>> {
        if frame.len() < OVERHEAD || frame[0] != MAGIC || frame[1] != VERSION {
            return None;
        }
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let mut sealed = Vec::with_capacity(frame.len() - 26);
        sealed.extend_from_slice(&frame[42..]);
        sealed.extend_from_slice(&frame[26..42]); // the tag trails the ciphertext
        let nonce = <&XNonce>::try_from(&frame[2..26]).expect("a 24-byte nonce");
        let mut inner = cipher
            .decrypt(nonce, Payload { msg: &sealed, aad: AD })
            .ok()?;
        if inner.len() < 16 {
            return None;
        }
        let sender = u64::from_le_bytes(inner[..8].try_into().unwrap());
        let counter = u64::from_le_bytes(inner[8..16].try_into().unwrap());
        if !self.senders.contains_key(&sender) {
            if self.senders.len() >= Self::MAX_SENDERS {
                // the sender seen first is an old connection's
                if let Some(oldest) = self
                    .senders
                    .iter()
                    .min_by_key(|(_, seen)| seen.order)
                    .map(|(id, _)| *id)
                {
                    self.senders.remove(&oldest);
                }
            }
            self.senders_seen += 1;
            self.senders.insert(sender, Seen { last: 0, window: 0, order: self.senders_seen });
        }
        let seen = self.senders.get_mut(&sender).unwrap();
        if !Self::fresh(seen, counter) {
            return None; // a replay
        }
        if let Some(out) = sender_out {
            *out = sender;
        }
        Some(inner.split_off(16))
    }
}

// --- the host's identity -------------------------------------------------------------------

pub type Seed = [u8; 32];
pub type PublicKey = [u8; 32];
pub type Signature = [u8; 64];

pub fn new_seed() -> Seed {
    let mut seed = [0u8; 32];
    random_bytes(&mut seed);
    seed
}

/// The expanded seed: secret scalar, the nonce prefix, and the public key.
fn expand_seed(seed: &Seed) -> (Scalar, [u8; 32], PublicKey) {
    let hash = blake2b_512(&[seed]);
    let mut a = [0u8; 32];
    a.copy_from_slice(&hash[..32]);
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&hash[32..]);
    let scalar = Scalar::from_bytes_mod_order(a);
    let public = EdwardsPoint::mul_base(&scalar).compress().to_bytes();
    (scalar, prefix, public)
}

pub fn public_key_of(seed: &Seed) -> PublicKey {
    expand_seed(seed).2
}

fn host_message(room: &str, nonce: &str) -> Vec<u8> {
    format!("LYNX SHARE live host v1|{room}|{nonce}").into_bytes()
}

pub fn sign_host(seed: &Seed, room: &str, nonce: &str) -> Signature {
    let (a, prefix, public) = expand_seed(seed);
    let message = host_message(room, nonce);
    let r = Scalar::from_bytes_mod_order_wide(&blake2b_512(&[&prefix, &message]));
    let r_point = EdwardsPoint::mul_base(&r).compress().to_bytes();
    let h = Scalar::from_bytes_mod_order_wide(&blake2b_512(&[&r_point, &public, &message]));
    let s = h * a + r;
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(&r_point);
    signature[32..].copy_from_slice(&s.to_bytes());
    signature
}

pub fn check_host(key: &PublicKey, room: &str, nonce: &str, signature: &Signature) -> bool {
    let message = host_message(room, nonce);
    let h = Scalar::from_bytes_mod_order_wide(&blake2b_512(&[
        &signature[..32],
        key,
        &message,
    ]));
    let Some(s) = Option::<Scalar>::from(Scalar::from_canonical_bytes(
        signature[32..].try_into().unwrap(),
    )) else {
        return false; // S >= L: malleable
    };
    let Some(a) = CompressedEdwardsY(*key).decompress() else {
        return false;
    };
    let Some(r) = CompressedEdwardsY(signature[..32].try_into().unwrap()).decompress() else {
        return false;
    };
    EdwardsPoint::mul_base(&s) == r + h * a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_code_round_trip() {
        // tests/Live169bTests.inc: live169b_invite_code_and_encryption (the code's part)
        let invite = Invite { room: "2syq75e66t".to_string(), secret: "abcdefghijklmnop".to_string() };
        let code = format_code(&invite);
        assert_eq!(code.len(), 36);
        assert!(code.starts_with("LYNX-2SYQ7-5E66T-"));
        let parsed = parse_code(&code).unwrap();
        assert_eq!(parsed.room, invite.room);
        assert_eq!(parsed.secret, invite.secret);

        // pasted with spaces, lower case, inside a link
        let loose = code.replace('-', " ").to_lowercase();
        assert_eq!(parse_code(&loose).unwrap().secret, invite.secret);
        let link = format!("https://lynx-share.com/join#{code}");
        assert_eq!(parse_code(&link).unwrap().room, invite.room);

        assert!(parse_code("LYNX-ABC").is_none());
        assert!(parse_code(&(code.clone() + "X")).is_none());
        assert!(parse_code("LYNX-2SYQ7-5E66T-!!!!-AAAA-AAAA-AAAA").is_none());
    }

    #[test]
    fn invite_code_forgives_lookalikes_and_needs_full_lengths() {
        assert_eq!(format_code(&Invite { room: "short".into(), secret: "x".repeat(16) }), "");
        assert_eq!(format_code(&Invite { room: "x".repeat(10), secret: "short".into() }), "");
        // 0/1/8 typed for O/I/B
        let typed = "lynx-2syq7-5e66t-abcd-efgh-ijkl-mn0p";
        let parsed = parse_code(typed).unwrap();
        assert_eq!(parsed.secret, "abcdefghijklmnop");
        assert_eq!(parsed.room, "2syq75e66t");
    }

    #[test]
    fn hex_round_trip_and_bounds() {
        let bytes = [0x00u8, 0x0f, 0xa5, 0xff];
        assert_eq!(to_hex(&bytes), "000fa5ff");
        assert_eq!(from_hex("000fa5ff", 4).unwrap(), bytes.to_vec());
        assert_eq!(from_hex("000FA5FF", 4).unwrap(), bytes.to_vec());
        assert_eq!(from_hex("000fa5f", 4), None);
        assert_eq!(from_hex("000fa5fff", 4), None);
        assert_eq!(from_hex("000fa5fg", 4), None);
        assert_eq!(to_hex(&[]), "");
        assert_eq!(from_hex("", 0).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn key_hex_is_exact_and_bounded() {
        // tests/Live169jTests.inc: the host identity's public key text
        let key: Vec<u8> = (0u8..32).collect();
        let hex = to_hex(&key);
        assert_eq!(hex.len(), 64);
        assert_eq!(from_hex(&hex, 32).unwrap(), key);
        assert_eq!(from_hex("12", 32), None);
        assert_eq!(from_hex(&"x".repeat(64), 32), None);
    }

    #[test]
    fn derive_matches_the_cpp_implementation() {
        // C++ LiveCrypto for invite { "2syq75e66t", "abcdefghijklmnop" }
        let keys = derive(&Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() });
        assert_eq!(to_hex(&keys.key), "a1c574c06bb2572efe9b045e9730bd0079f7d2d3e4d1a731545b5f81c8de4fb7");
        assert_eq!(keys.relay_token, "01a7e09b0baced8338d84328612cb215f98de2ecb6c399fc5361d4f0a55004c0");
    }

    #[test]
    fn derive_separates_the_domains() {
        // tests/Live169bTests.inc: the token depends on the secret only; the key on the room too
        let invite = Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() };
        let keys = derive(&invite);
        assert_eq!(derive(&invite.clone()), keys);
        let mut other_invite = invite.clone();
        other_invite.secret.replace_range(..1, "b");
        let other = derive(&other_invite);
        assert_ne!(other.key, keys.key);
        assert_ne!(other.relay_token, keys.relay_token);
        let mut other_room = invite.clone();
        other_room.room.replace_range(..1, "3");
        let moved = derive(&other_room);
        assert_eq!(moved.relay_token, keys.relay_token);
        assert_ne!(moved.key, keys.key);
        // the relay token tells nothing about the key
        assert!(!keys.key.windows(4).any(|w| to_hex(w) == keys.relay_token[..8]));
    }

    #[test]
    fn sealer_and_opener_round_trip_and_refuse_replays() {
        // tests/Live169bTests.inc: live169b_invite_code_and_encryption (the frame's part)
        let keys = derive(&Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() });
        let mut host = Sealer::new(keys.key);
        let mut guest = Sealer::new(keys.key);
        let mut rx = Opener::new(keys.key);
        let message = b"hello\x00\x01\x02";
        let frame = host.seal(message);
        assert_eq!(frame.len(), message.len() + OVERHEAD);
        let mut sender = 0;
        let opened = rx.open(&frame, Some(&mut sender)).unwrap();
        assert_eq!(opened, message);
        assert_eq!(sender, host.id());
        assert_ne!(host.id(), guest.id());
        assert!(rx.open(&frame, None).is_none()); // replayed

        let mut tampered = host.seal(message);
        *tampered.last_mut().unwrap() ^= 1;
        assert!(rx.open(&tampered, None).is_none());

        let other = derive(&Invite { room: "2syq75e66t".into(), secret: "abcdefghijklbop".into() });
        let mut wrong = Opener::new(other.key);
        assert!(wrong.open(&guest.seal(message), None).is_none());

        // two senders are numbered apart; an empty message is fine
        assert!(rx.open(&guest.seal(message), None).is_some());
        assert!(rx.open(&host.seal(b""), None).unwrap().is_empty());
        assert!(rx.open(&host.seal(b""), None).unwrap().is_empty());

        // nothing of the plain text is visible in the frame
        let big = vec![b'A'; 200];
        let sealed = host.seal(&big);
        assert!(!sealed.windows(16).any(|w| w == &big[..16]));
    }

    #[test]
    fn opener_accepts_a_frame_sealed_by_the_cpp_implementation() {
        // C++ Sealer over the derived key, sender 13751532889658986474, message "hello\0\1\2"
        let keys = derive(&Invite { room: "2syq75e66t".into(), secret: "abcdefghijklmnop".into() });
        let frame = from_hex(
            "4c019c2d99741cd0d6b88d8e9276f6c9b6fd5baf1d2f33bea44d8e2240b91fc53002787dd437ea32f6f6a91f4a532c1cd52d9f50382fc3de3ce0c7d81a0716ffb670",
            OVERHEAD + 8,
        )
        .unwrap();
        let mut rx = Opener::new(keys.key);
        let mut sender = 0;
        let opened = rx.open(&frame, Some(&mut sender)).unwrap();
        assert_eq!(opened, b"hello\x00\x01\x02");
        assert_eq!(sender, 13751532889658986474);
        assert!(rx.open(&frame, None).is_none());
    }

    #[test]
    fn anti_replay_window_takes_out_of_order_frames_once() {
        let mut seen = Seen { last: 0, window: 0, order: 0 };
        assert!(!Opener::fresh(&mut seen, 0));
        assert!(Opener::fresh(&mut seen, 1));
        assert!(Opener::fresh(&mut seen, 3));
        assert!(Opener::fresh(&mut seen, 2)); // still inside the window, once
        assert!(!Opener::fresh(&mut seen, 2));
        assert!(!Opener::fresh(&mut seen, 3));
        assert!(Opener::fresh(&mut seen, 4));
        assert!(Opener::fresh(&mut seen, 68)); // shift 64: only 4 stays inside
        assert!(!Opener::fresh(&mut seen, 4));
        assert!(Opener::fresh(&mut seen, 67));
        assert!(Opener::fresh(&mut seen, 1000)); // a far jump clears the window
        assert!(!Opener::fresh(&mut seen, 68));
        assert!(Opener::fresh(&mut seen, 999));
    }

    #[test]
    fn host_identity_matches_the_cpp_implementation() {
        // C++ publicKeyOf / signHost for seed 0, 1, …, 31
        let seed: Seed = std::array::from_fn(|i| i as u8);
        let public = public_key_of(&seed);
        assert_eq!(to_hex(&public), "f65333fa6303b6a23defd7de2af8aa461cb047ccbf12d4edd29ef3b1eba6706b");
        let signature = sign_host(&seed, "abcdefghij", "nonce-1");
        assert_eq!(
            to_hex(&signature),
            "c95f7f8cb76de5965bd10cfb3d8e7fff56469e6954c8a5e1f21596951b62e0c7305c254575a980e4be3199e12c8c9804ad33952385fcf442cd7f84e05a0e2f06"
        );
        assert!(check_host(&public, "abcdefghij", "nonce-1", &signature));
        assert!(!check_host(&public, "abcdefghij", "nonce-2", &signature)); // another guest's nonce
        assert!(!check_host(&public, "abcdefghik", "nonce-1", &signature));
        let mut bent = signature;
        bent[5] ^= 1;
        assert!(!check_host(&public, "abcdefghij", "nonce-1", &bent));
        let pretender = public_key_of(&new_seed());
        assert!(!check_host(&pretender, "abcdefghij", "nonce-1", &signature));
        assert_eq!(public_key_of(&seed), public); // the seed is not wiped

        let mut back = [0u8; 32];
        back.copy_from_slice(&from_hex(&to_hex(&public), 32).unwrap());
        assert_eq!(back, public);
    }

    #[test]
    fn host_identity_round_trips_and_rejects_s_beyond_l() {
        let seed = new_seed();
        let public = public_key_of(&seed);
        let signature = sign_host(&seed, "room", "nonce");
        assert!(check_host(&public, "room", "nonce", &signature));

        // S = L is not canonical (Monocypher's is_above_l refuses it too)
        let mut malleable = signature;
        malleable[32..].copy_from_slice(&[
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
            0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
        ]);
        assert!(!check_host(&public, "room", "nonce", &malleable));
    }

    #[test]
    fn new_secret_is_sixteen_of_the_alphabet() {
        let a = new_secret();
        assert_eq!(a.len(), 16);
        assert!(a.bytes().all(|b| ALPHABET.contains(&b)));
        assert_ne!(a, new_secret());
    }
}

//! Small SHA-256 (FIPS 180-4), used to check that a file read from the user's FL installation is the exact build whose
//! layout was decoded (e.g. BooBass's engine DLL, REA_rodada29 §4.1). Port of `core/Sha256.h`.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];


const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn compress(h: &mut [u32; 8], block: &[u8]) {
    debug_assert_eq!(block.len(), 64);
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = ((block[4 * i] as u32) << 24)
            | ((block[4 * i + 1] as u32) << 16)
            | ((block[4 * i + 2] as u32) << 8)
            | (block[4 * i + 3] as u32);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..64 {
        let t1 = hh
            .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
            .wrapping_add((e & f) ^ (!e & g))
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
            .wrapping_add((a & b) ^ (a & c) ^ (b & c));
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

fn hex_of(h: &[u32; 8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for v in h {
        for i in (0..8).rev() {
            out.push(HEX[((v >> (4 * i)) & 15) as usize] as char);
        }
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = H0;
    let mut msg: Vec<u8> = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    for i in (0..8).rev() {
        msg.push((bits >> (8 * i)) as u8);
    }
    for block in msg.chunks_exact(64) {
        compress(&mut h, block);
    }
    hex_of(&h)
}

// SHA-256 of a Windows DLL's image without its Authenticode signature (round 169g, discussion #56): the bytes up to the
// certificate table, with the PE checksum and the certificate directory entry zeroed. Image-Line ships the same engine
// DLL signed in one installer and unsigned (or signed again) in another: the whole-file hash then changed although the
// code and data LYNX reads were identical (FL Slayer's engine in FL Studio 2025 vs 2026). For an unsigned file whose
// checksum is 0 this equals the whole-file hash, so hashes taken from such files stay valid.
pub fn pe_image_sha256_hex(b: &[u8]) -> String {
    let u16_at = |at: usize| -> u32 {
        if at + 2 <= b.len() {
            (b[at] as u32) | ((b[at + 1] as u32) << 8)
        } else {
            0
        }
    };
    let u32_at = |at: usize| -> u32 { u16_at(at) | (u16_at(at + 2) << 16) };
    let pe = u32_at(0x3c) as usize;
    if b.len() < 0x100 || pe + 24 + 0x90 > b.len() || u32_at(pe) != 0x0000_4550 {
        return sha256_hex(b);
    }
    let opt = pe + 24;
    let security = opt + (if u16_at(opt) == 0x20b { 112 } else { 96 }) + 4 * 8; // data directory 4
    if security + 8 > b.len() {
        return sha256_hex(b);
    }
    let cert_at = u32_at(security) as usize;
    let end = if cert_at > security + 8 && cert_at <= b.len() {
        cert_at
    } else {
        b.len()
    };
    let mut image: Vec<u8> = b[..end].to_vec();
    for byte in &mut image[opt + 64..opt + 68] {
        *byte = 0;
    }
    for byte in &mut image[security..security + 8] {
        *byte = 0;
    }
    sha256_hex(&image)
}

// The same SHA-256 fed in pieces (round 168a: the media of a project package are hashed while they are read, without
// holding a whole recording in memory).
pub struct Sha256Stream {
    h: [u32; 8],
    block: [u8; 64],
    fill: usize,
    total: u64,
}

impl Default for Sha256Stream {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256Stream {
    pub fn new() -> Self {
        Sha256Stream { h: H0, block: [0; 64], fill: 0, total: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let take = (64 - self.fill).min(data.len());
            self.block[self.fill..self.fill + take].copy_from_slice(&data[..take]);
            self.fill += take;
            data = &data[take..];
            if self.fill == 64 {
                let block = self.block;
                compress(&mut self.h, &block);
                self.fill = 0;
            }
        }
    }

    pub fn hex(&mut self) -> String {
        let bits = self.total.wrapping_mul(8);
        self.update(&[0x80]);
        while self.fill != 56 {
            self.update(&[0]);
        }
        let mut length = [0u8; 8];
        for i in 0..8 {
            length[i] = (bits >> (8 * (7 - i))) as u8;
        }
        self.update(&length);
        hex_of(&self.h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a minimal PE32+ header: "MZ", e_lfanew, "PE\0\0", optional header magic 0x20B, checksum and certificate directory
    fn fake_pe(checksum: u32, cert_at: u32, size: usize) -> Vec<u8> {
        let mut b = vec![0x11u8; size];
        let put32 = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        b[0] = b'M';
        b[1] = b'Z';
        put32(&mut b, 0x3c, 0x80);
        put32(&mut b, 0x80, 0x0000_4550);
        b[0x80 + 24] = 0x0b;
        b[0x80 + 25] = 0x02;
        put32(&mut b, 0x80 + 24 + 64, checksum);
        put32(&mut b, 0x80 + 24 + 112 + 32, cert_at);
        put32(&mut b, 0x80 + 24 + 112 + 36, if cert_at != 0 { (size as u32) - cert_at } else { 0 });
        b
    }

    // crash169g_pe_image_hash_ignores_the_signature
    #[test]
    fn pe_image_hash_ignores_the_signature() {
        // unsigned, checksum 0: the whole-file hash (so the hashes LYNX already had stay valid)
        let plain = fake_pe(0, 0, 0x2000);
        assert_eq!(pe_image_sha256_hex(&plain), sha256_hex(&plain));
        // the same image signed (a checksum, a certificate table appended): the same image hash
        let mut signed_copy = fake_pe(0x1234567, 0x2000, 0x2400);
        for byte in &mut signed_copy[0x2000..] {
            *byte = 0x99;
        }
        assert_eq!(pe_image_sha256_hex(&signed_copy), pe_image_sha256_hex(&plain));
        assert_ne!(sha256_hex(&signed_copy), sha256_hex(&plain));
        // a different image: a different hash; not a PE: the plain hash
        let mut other = plain.clone();
        other[0x1800] ^= 1;
        assert_ne!(pe_image_sha256_hex(&other), pe_image_sha256_hex(&plain));
        let text = b"hello";
        assert_eq!(pe_image_sha256_hex(text), sha256_hex(text));
    }

    // session168a_streaming_sha256 + update166b_checksum_verification (streaming part)
    #[test]
    fn streaming_sha256() {
        // the streaming hash equals the one-shot one for every split (packages hash media while reading them)
        let mut data = vec![0u8; 1000];
        for (i, byte) in data.iter_mut().enumerate() {
            *byte = (i as u32 * 7 + 3) as u8;
        }
        for size in [0usize, 55, 56, 64, 1000] {
            for piece in [1usize, 63, 64, 200] {
                let mut stream = Sha256Stream::new();
                let mut at = 0;
                while at < size {
                    let take = piece.min(size - at);
                    stream.update(&data[at..at + take]);
                    at += take;
                }
                assert_eq!(stream.hex(), sha256_hex(&data[..size]), "size {size} piece {piece}");
            }
        }
        let mut abc = Sha256Stream::new();
        abc.update(b"abc");
        assert_eq!(abc.hex(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // update166b: every length around the block and padding edges, in odd-sized pieces
        let bytes: Vec<u8> = (0..300u32).map(|i| (i * 37 + 11) as u8).collect();
        for n in [0usize, 1, 55, 56, 63, 64, 65, 119, 120, 128, 300] {
            let mut stream = Sha256Stream::new();
            let mut at = 0;
            while at < n {
                let take = 7.min(n - at);
                stream.update(&bytes[at..at + take]);
                at += take;
            }
            assert_eq!(stream.hex(), sha256_hex(&bytes[..n]), "n {n}");
        }
    }

    // FIPS 180-2 one-shot vectors (also the update166b abc check)
    #[test]
    fn known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"LYNX SHARE setup") .len(),
            64
        );
    }
}

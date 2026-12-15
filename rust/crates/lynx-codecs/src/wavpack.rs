//! Port of `src/core/WavPack.{h,cpp}`: WavPack (.wv) decoding for samples and
//! audio clips, using the pure-Rust decoder in `lynx-codecs-c` (itself a port
//! of the official vendored C library).

use lynx_codecs_c::WavpackFile;

/// `SEEK_SET` for [`MemoryReader::set_pos_rel`] (the C stdio values the
/// `WavpackStreamReader64` callbacks receive).
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;
pub const SEEK_END: i32 = 2;
/// `EOF` as returned by [`MemoryReader::push_back_byte`] at position 0.
pub const EOF: i32 = -1;

/// The in-memory stream the C++ wrapper hands to libwavpack
/// (`Memory` + its `readBytes`/`getPos`/`setPosAbs`/`setPosRel`/
/// `pushBackByte`/`getLength`/`canSeek` callbacks in `core/WavPack.cpp`),
/// ported callback for callback. The Rust decoder in `lynx-codecs-c` reads
/// the same byte slice directly, so this ports the wrapper's reader logic
/// as its own unit (with its quirks: `push_back_byte` only steps `pos`
/// back — it clears `pushed` without storing the byte, so the next read
/// re-reads the byte at the stepped-back position, and `pushed` is
/// therefore never observed set through these callbacks).
pub struct MemoryReader<'a> {
    data: &'a [u8],
    pos: i64,
    pushed: i32,
}

impl<'a> MemoryReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        MemoryReader { data, pos: 0, pushed: -1 }
    }

    /// `readBytes`: a pending pushed byte goes first, then up to `dest.len()`
    /// bytes from the current position (never past the end). Returns the
    /// number of bytes read.
    pub fn read_bytes(&mut self, dest: &mut [u8]) -> i32 {
        let count = dest.len() as i64;
        let mut done: i64 = 0;
        if self.pushed >= 0 && count > 0 {
            dest[0] = self.pushed as u8;
            self.pushed = -1;
            done += 1;
        }
        let n = (count - done).min((self.data.len() as i64 - self.pos).max(0));
        let start = (self.pos.max(0) as usize).min(self.data.len());
        let n = n.max(0) as usize;
        dest[done as usize..done as usize + n].copy_from_slice(&self.data[start..start + n]);
        self.pos += n as i64;
        (done + n as i64) as i32
    }

    /// `getPos`: the pushed-back byte counts as not yet read.
    pub fn get_pos(&self) -> i64 {
        if self.pushed >= 0 { self.pos - 1 } else { self.pos }
    }

    /// `setPosAbs`: clamp to `[0, size]`, drop any pushed byte; returns 0.
    pub fn set_pos_abs(&mut self, pos: i64) -> i32 {
        self.pushed = -1;
        self.pos = pos.clamp(0, self.data.len() as i64);
        0
    }

    /// `setPosRel`: `SEEK_SET` from 0, `SEEK_END` from the size, anything
    /// else from [`get_pos`](Self::get_pos); then `setPosAbs` (clamped).
    pub fn set_pos_rel(&mut self, delta: i64, mode: i32) -> i32 {
        let base = match mode {
            SEEK_SET => 0,
            SEEK_END => self.data.len() as i64,
            _ => self.get_pos(),
        };
        self.set_pos_abs(base.wrapping_add(delta))
    }

    /// `pushBackByte`: step one byte back (`EOF` at position 0); the byte
    /// argument is returned but not stored (see the struct note).
    pub fn push_back_byte(&mut self, c: i32) -> i32 {
        if self.pos <= 0 {
            return EOF;
        }
        self.pos -= 1;
        self.pushed = -1;
        c
    }

    /// `getLength`.
    pub fn get_length(&self) -> i64 {
        self.data.len() as i64
    }

    /// `canSeek` always answers 1.
    pub fn can_seek() -> i32 {
        1
    }
}

/// Decoded audio: planar channels in −1..1, plus the sample rate.
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
}

/// Decodes a complete in-memory `.wv` file. `None` when the file is not valid
/// WavPack (or is a format the two-channel wrapper does not accept).
///
/// Mirrors `lynx::decodeWavPack`: at most two channels
/// (`OPEN_2CH_MAX`), normalized integer samples
/// (`OPEN_NORMALIZE`), float data reinterpreted as `f32`, non-finite values
/// replaced by zero, and `bits` in 1..=32.
pub fn decode_wavpack(data: &[u8]) -> Option<DecodedAudio> {
    if data.len() < 32 || &data[..4] != b"wvpk" {
        return None;
    }

    // WavpackFile::open uses OPEN_NORMALIZE | OPEN_2CH_MAX, like the wrapper.
    let mut file = WavpackFile::open(data).ok()?;

    let channels = file.num_channels();
    let total = file.total_samples();
    let is_float = file.is_float();
    let bits = file.bits_per_sample();
    let sample_rate = file.sample_rate();

    if !(1..=2).contains(&channels)
        || total <= 0
        || total > (1i64 << 31)
        || sample_rate < 1000
        || !(1..=32).contains(&bits)
    {
        return None;
    }

    let ch = channels as usize;
    let total = total as usize;
    let mut out = DecodedAudio {
        channels: vec![vec![0.0f32; total]; ch],
        sample_rate: sample_rate as f64,
    };
    // right-aligned integers: the C++ divides by 2^(bits-1)
    let scale = if is_float {
        1.0f32
    } else {
        1.0f32 / (1u32 << (bits - 1)) as f32
    };
    let mut buffer = vec![0i32; 4096 * ch];
    let mut done = 0usize;
    while done < total {
        let want = (4096).min(total - done) as u32;
        let got = file.unpack_samples(&mut buffer, want) as usize;
        if got == 0 {
            break;
        }
        for i in 0..got {
            for c in 0..ch {
                let raw = buffer[i * ch + c];
                let v = if is_float {
                    // the C++ memcpy's the int32 bits into a float
                    f32::from_bits(raw as u32)
                } else {
                    raw as f32 * scale
                };
                out.channels[c][done + i] = if v.is_finite() { v } else { 0.0 };
            }
        }
        done += got;
    }

    for channel in &mut out.channels {
        channel.truncate(done);
    }
    if done > 0 { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_values(raw: &[u8], bytes: usize) -> Vec<i32> {
        match bytes {
            2 => raw
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as i32)
                .collect(),
            3 => raw
                .chunks_exact(3)
                .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], 0]) << 8) >> 8)
                .collect(),
            4 => raw
                .chunks_exact(4)
                .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
            _ => panic!("unexpected sample width"),
        }
    }

    // Exact PCM: the C++ wrapper scales right-aligned integers by 2^(1-bits)
    // and reinterprets float data's bits; the raw dumps are `wvunpack --raw`.
    fn check_fixture(name: &str, channels: usize, bytes: usize, bits: i32, is_float: bool) {
        let wv = match name {
            "stereo16" => include_bytes!("../tests/fixtures/stereo16.wv").as_slice(),
            "mono16" => include_bytes!("../tests/fixtures/mono16.wv").as_slice(),
            "stereo24" => include_bytes!("../tests/fixtures/stereo24.wv").as_slice(),
            "float32" => include_bytes!("../tests/fixtures/float32.wv").as_slice(),
            "hybrid" => include_bytes!("../tests/fixtures/hybrid.wv").as_slice(),
            _ => unreachable!(),
        };
        let raw = match name {
            "stereo16" => include_bytes!("../tests/fixtures/stereo16.raw").as_slice(),
            "mono16" => include_bytes!("../tests/fixtures/mono16.raw").as_slice(),
            "stereo24" => include_bytes!("../tests/fixtures/stereo24.raw").as_slice(),
            "float32" => include_bytes!("../tests/fixtures/float32.raw").as_slice(),
            "hybrid" => include_bytes!("../tests/fixtures/hybrid.raw").as_slice(),
            _ => unreachable!(),
        };

        let d = decode_wavpack(wv).unwrap_or_else(|| panic!("{name}: decodes"));
        assert_eq!(d.channels.len(), channels, "{name}");
        assert!(d.sample_rate >= 1000.0, "{name}");
        let scale = 1.0f32 / (1u32 << (bits - 1)) as f32;
        let expected: Vec<f32> = raw_values(raw, bytes)
            .into_iter()
            .map(|v| if is_float { f32::from_bits(v as u32) } else { v as f32 * scale })
            .collect();
        let frames = d.channels[0].len();
        assert_eq!(frames * channels, expected.len(), "{name}");
        for i in 0..frames {
            for c in 0..channels {
                assert_eq!(
                    d.channels[c][i].to_bits(),
                    expected[i * channels + c].to_bits(),
                    "{name}: frame {i} channel {c}"
                );
            }
        }
    }

    #[test]
    fn lossless_pcm_is_exact() {
        check_fixture("stereo16", 2, 2, 16, false);
        check_fixture("mono16", 1, 2, 16, false);
        check_fixture("stereo24", 2, 3, 24, false);
        check_fixture("float32", 2, 4, 32, true);
        check_fixture("hybrid", 2, 2, 16, false);
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(decode_wavpack(&[]).is_none());
        assert!(decode_wavpack(b"wvpk").is_none());
        assert!(decode_wavpack(&[0u8; 64]).is_none());
    }

    #[test]
    fn memory_reader_matches_the_cpp_callbacks() {
        // readBytes / getPos / getLength / canSeek over "wvpk..." bytes.
        let mut r = MemoryReader::new(b"wvpk-abcdef");
        assert_eq!(r.get_length(), 11);
        assert_eq!(MemoryReader::can_seek(), 1);
        assert_eq!(r.get_pos(), 0);
        let mut buf = [0u8; 4];
        assert_eq!(r.read_bytes(&mut buf), 4);
        assert_eq!(&buf, b"wvpk");
        assert_eq!(r.get_pos(), 4);
        // a short read at the end stops at the buffer size
        assert_eq!(r.set_pos_abs(9), 0);
        assert_eq!(r.read_bytes(&mut buf), 2);
        assert_eq!(&buf[..2], b"ef");
        assert_eq!(r.read_bytes(&mut buf), 0);
        // an empty read reads nothing and does not move
        assert_eq!(r.read_bytes(&mut []), 0);
        assert_eq!(r.get_pos(), 11);
    }

    #[test]
    fn memory_reader_seeking_and_pushback_match_the_cpp() {
        let mut r = MemoryReader::new(b"wvpk-abcdef");
        // setPosAbs clamps into [0, size]
        assert_eq!(r.set_pos_abs(-5), 0);
        assert_eq!(r.get_pos(), 0);
        assert_eq!(r.set_pos_abs(9999), 0);
        assert_eq!(r.get_pos(), 11);
        // setPosRel: SEEK_SET / SEEK_END / SEEK_CUR (and any other mode is CUR)
        assert_eq!(r.set_pos_rel(5, SEEK_SET), 0);
        assert_eq!(r.get_pos(), 5);
        assert_eq!(r.set_pos_rel(-2, SEEK_END), 0);
        assert_eq!(r.get_pos(), 9);
        assert_eq!(r.set_pos_rel(1, SEEK_CUR), 0);
        assert_eq!(r.get_pos(), 10);
        assert_eq!(r.set_pos_rel(-1, 99), 0);
        assert_eq!(r.get_pos(), 9);
        // relative seeks clamp through setPosAbs
        assert_eq!(r.set_pos_rel(-100, SEEK_SET), 0);
        assert_eq!(r.get_pos(), 0);
        assert_eq!(r.set_pos_rel(100, SEEK_SET), 0);
        assert_eq!(r.get_pos(), 11);

        // pushBackByte at 0 is EOF and does not move
        assert_eq!(r.set_pos_abs(0), 0);
        assert_eq!(r.push_back_byte(b'x' as i32), EOF);
        assert_eq!(r.get_pos(), 0);
        // after reading "wv", pushback steps back one byte: the byte argument
        // is returned but not stored, so the next read re-reads the byte at
        // the stepped-back position (the C++ clears `pushed` and re-reads
        // from data), not the pushed value.
        let mut two = [0u8; 2];
        assert_eq!(r.read_bytes(&mut two), 2);
        assert_eq!(r.push_back_byte(0xAB), 0xAB);
        assert_eq!(r.get_pos(), 1);
        let mut one = [0u8; 1];
        assert_eq!(r.read_bytes(&mut one), 1);
        assert_eq!(one, [b'v']);
        assert_eq!(r.get_pos(), 2);
    }

    #[test]
    fn truncated_and_corrupted_never_panic() {
        let data = include_bytes!("../tests/fixtures/stereo16.wv");
        for cut in (0..data.len()).step_by(37) {
            let _ = decode_wavpack(&data[..cut]);
        }
        for pos in (0..data.len()).step_by(53) {
            let mut bad = data.to_vec();
            bad[pos] ^= 0xff;
            let _ = decode_wavpack(&bad);
        }
    }
}

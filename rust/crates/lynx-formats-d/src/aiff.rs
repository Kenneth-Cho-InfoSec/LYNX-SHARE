//! AIFF / AIFF-C reader for the sample library. Port of what JUCE's AIFF reader hands the library:
//! integer PCM (8 / 16 / 24 / 32-bit), little-endian `sowt`, 32 / 64-bit float and G.711 µ-law / A-law
//! AIFF-C files. Unsupported AIFF-C compressions are refused (see [`REFUSED_COMPRESSIONS`]).

use crate::audio::DecodedAudio;

/// AIFF-C compressions this reader deliberately refuses: Apple MACE 3:1 / 6:1 (`MAC3` / `MAC6`) and
/// GSM 06.10 (`GSM `). There is no reference decoder for any of them in `third_party` (checked: no
/// MACE/GSM codec is vendored there), so an unvalidated port cannot be checked against the reference
/// behaviour the IMA4 decoder is checked against — and JUCE's AIFF reader does not decode them
/// either. Refusing (returning `None` from [`decode`]) beats mis-decoding them as PCM. Add a decoder
/// here only together with a vendored reference (or ffmpeg-generated fixtures, as `ima4` was made).
pub const REFUSED_COMPRESSIONS: [&[u8; 4]; 3] = [b"MAC3", b"MAC6", b"GSM "];

/// Whether bytes are an AIFF or AIFF-C file.
pub fn is_aiff(d: &[u8]) -> bool {
    d.len() >= 12 && &d[0..4] == b"FORM" && (&d[8..12] == b"AIFF" || &d[8..12] == b"AIFC")
}

fn u16be(d: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([d[at], d[at + 1]])
}

fn u32be(d: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// An 80-bit IEEE extended float (AIFF's sample rate), as f64.
fn extended80(d: &[u8]) -> f64 {
    let sign = if d[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let exponent = (((d[0] & 0x7F) as i32) << 8) | d[1] as i32;
    let mantissa = u64::from_be_bytes([d[2], d[3], d[4], d[5], d[6], d[7], d[8], d[9]]);
    if exponent == 0 && mantissa == 0 {
        return 0.0;
    }
    sign * (mantissa as f64) * 2f64.powi(exponent - 16383 - 63)
}

fn ulaw(v: u8) -> f32 {
    let v = !v;
    let sign = if v & 0x80 != 0 { -1.0 } else { 1.0 };
    let exponent = ((v >> 4) & 7) as i32;
    let mantissa = (v & 0x0F) as i32;
    let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    (sign * magnitude as f32) / 32768.0
}

fn alaw(v: u8) -> f32 {
    let v = v ^ 0x55;
    let sign = if v & 0x80 != 0 { 1.0 } else { -1.0 };
    let exponent = ((v >> 4) & 7) as i32;
    let mantissa = (v & 0x0F) as i32;
    let magnitude = if exponent == 0 { (mantissa << 4) + 8 } else { ((mantissa << 4) + 0x108) << (exponent - 1) };
    sign * magnitude as f32 / 32768.0
}

// IMA ADPCM step and index tables (Apple's 4:1 IMA).
const IMA_STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const IMA_INDEX: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Apple's IMA4: packets of 64 frames, 34 bytes per channel (a 16-bit starting sample, then 32 bytes
/// of nibbles, low nibble first).
fn decode_ima4(d: &[u8], start: usize, length: usize, channels: usize, rate: f64) -> Option<DecodedAudio> {
    const BLOCK: usize = 34;
    const FRAMES: usize = 64;
    let available = length.min(d.len() - start);
    let packet = BLOCK * channels;
    let packets = available / packet;
    if packets == 0 {
        return None;
    }
    let mut out = DecodedAudio {
        sample_rate: rate,
        bits_per_sample: 16,
        uses_floating_point_data: true,
        channels: vec![Vec::with_capacity(packets * FRAMES); channels],
    };
    // The state runs on across packets (the reference decoder only takes the first packet's
    // starting samples; later 16-bit block headers are skipped).
    let mut predictor = vec![0i32; channels];
    let mut index = vec![0i32; channels];
    for p in 0..packets {
        for c in 0..channels {
            let block = &d[start + p * packet + c * BLOCK..][..BLOCK];
            if p == 0 {
                predictor[c] = i16::from_be_bytes([block[0], block[1]]) as i32;
            }
            for byte in &block[2..] {
                // Apple's order: the low nibble first
                for nibble in [byte & 0x0F, byte >> 4] {
                    let step = IMA_STEP[index[c] as usize];
                    let mut diff = step >> 3;
                    if nibble & 4 != 0 {
                        diff += step;
                    }
                    if nibble & 2 != 0 {
                        diff += step >> 1;
                    }
                    if nibble & 1 != 0 {
                        diff += step >> 2;
                    }
                    predictor[c] = if nibble & 8 != 0 {
                        predictor[c] - diff
                    } else {
                        predictor[c] + diff
                    }
                    .clamp(-32768, 32767);
                    index[c] = (index[c] + IMA_INDEX[(nibble & 7) as usize]).clamp(0, 88);
                    out.channels[c].push(predictor[c] as f32 / 32768.0);
                }
            }
        }
    }
    Some(out)
}

/// Decodes an AIFF / AIFF-C file. `None` when it has no usable COMM / SSND pair, an unsupported
/// compression, or no frames.
pub fn decode(d: &[u8]) -> Option<DecodedAudio> {
    if !is_aiff(d) {
        return None;
    }
    let is_aifc = &d[8..12] == b"AIFC";
    let mut channels = 0usize;
    let mut frames = 0usize;
    let mut bits = 0usize;
    let mut rate = 0.0f64;
    let mut compression = *b"NONE";
    let mut have_comm = false;
    let mut data: Option<(usize, usize)> = None; // (start, length)

    let mut pos = 12usize;
    while pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let size = u32be(d, pos + 4) as usize;
        let body = pos + 8;
        if body + size > d.len() {
            // a truncated last chunk: take what is there for SSND, refuse for COMM
            if id == b"SSND" && size >= 8 && body + 4 <= d.len() && have_comm {
                // skip the 8-byte offset / block-size header, as the complete-chunk branch does
                let offset = u32be(d, body) as usize;
                let start = body + 8 + offset;
                if start <= d.len() {
                    data = Some((start, d.len() - start));
                }
            }
            break;
        }
        if id == b"COMM" && size >= 18 {
            channels = u16be(d, body) as usize;
            frames = u32be(d, body + 2) as usize;
            bits = u16be(d, body + 6) as usize;
            rate = extended80(&d[body + 8..body + 18]);
            compression = if is_aifc && size >= 22 { [d[body + 18], d[body + 19], d[body + 20], d[body + 21]] } else { *b"NONE" };
            have_comm = true;
        } else if id == b"SSND" && size >= 8 {
            let offset = u32be(d, body) as usize;
            let start = body + 8 + offset;
            if start <= d.len() {
                data = Some((start, size - 8 - offset.min(size - 8)));
            }
        }
        pos = body + size + (size & 1);
    }

    let (start, length) = data?;
    if !have_comm || channels == 0 || channels > 8 || frames == 0 || !(1000.0..=768000.0).contains(&rate) {
        return None;
    }
    // MACE 3/6 and GSM: documented refusal (see REFUSED_COMPRESSIONS) — never read as PCM.
    if is_aifc && REFUSED_COMPRESSIONS.contains(&&compression) {
        return None;
    }
    if is_aifc
        && !matches!(
            &compression,
            b"NONE" | b"twos" | b"sowt" | b"fl32" | b"FL32" | b"fl64" | b"FL64" | b"ulaw" | b"ULAW"
                | b"alaw" | b"ALAW" | b"ima4"
        )
    {
        return None;
    }
    if &compression == b"ima4" {
        return decode_ima4(d, start, length, channels, rate);
    }
    let is_float = matches!(&compression, b"fl32" | b"FL32" | b"fl64" | b"FL64");
    let bytes_per_sample = if is_float {
        if &compression == b"fl64" || &compression == b"FL64" {
            8
        } else {
            4
        }
    } else if matches!(&compression, b"ulaw" | b"ULAW" | b"alaw" | b"ALAW") {
        1
    } else {
        (bits / 8).clamp(1, 4)
    };
    let little_endian = &compression == b"sowt";
    let block = channels * bytes_per_sample;
    if block == 0 {
        return None;
    }
    let available = length.min(d.len() - start) / block;
    let frames = frames.min(available);
    if frames == 0 {
        return None;
    }

    let mut out = DecodedAudio {
        sample_rate: rate,
        bits_per_sample: (bytes_per_sample * 8) as u16,
        uses_floating_point_data: is_float,
        channels: vec![Vec::with_capacity(frames); channels],
    };
    for f in 0..frames {
        for c in 0..channels {
            let at = start + (f * channels + c) * bytes_per_sample;
            let p = &d[at..at + bytes_per_sample];
            let v = if is_float {
                if bytes_per_sample == 4 {
                    f32::from_bits(u32::from_be_bytes([p[0], p[1], p[2], p[3]])) as f64
                } else {
                    f64::from_bits(u64::from_be_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]]))
                }
            } else if matches!(&compression, b"ulaw" | b"ULAW") {
                ulaw(p[0]) as f64
            } else if matches!(&compression, b"alaw" | b"ALAW") {
                alaw(p[0]) as f64
            } else {
                // signed big-endian (AIFF), or little-endian for AIFC's sowt
                let mut raw: i64 = if little_endian {
                    let mut x = 0i64;
                    for (k, b) in p.iter().enumerate() {
                        x |= (*b as i64) << (8 * k);
                    }
                    x
                } else {
                    let mut x = 0i64;
                    for b in p {
                        x = (x << 8) | *b as i64;
                    }
                    x
                };
                let shift = 64 - bytes_per_sample * 8;
                raw = (raw << shift) >> shift; // sign-extend
                raw as f64 / (1i64 << (bytes_per_sample * 8 - 1)) as f64
            };
            out.channels[c].push(v as f32);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);
    impl Bytes {
        fn new() -> Self {
            Self(Vec::new())
        }
        fn u16(&mut self, v: u16) {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        fn u32(&mut self, v: u32) {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        fn add(&mut self, v: &[u8]) {
            self.0.extend_from_slice(v);
        }
        fn chunk(&mut self, id: &[u8; 4], body: &[u8]) {
            self.add(id);
            self.u32(body.len() as u32);
            self.add(body);
            if body.len() & 1 != 0 {
                self.0.push(0);
            }
        }
    }

    fn extended80_of(rate: f64) -> [u8; 10] {
        // encode a positive value: exponent bias 16383, 64-bit mantissa with the leading bit set
        let mut exponent = 16383i32;
        let mut value = rate;
        while value >= 2.0 {
            value /= 2.0;
            exponent += 1;
        }
        while value < 1.0 {
            value *= 2.0;
            exponent -= 1;
        }
        let mantissa = (value * 2f64.powi(63)) as u64;
        let mut out = [0u8; 10];
        out[0] = ((exponent >> 8) as u8) & 0x7F;
        out[1] = exponent as u8;
        out[2..].copy_from_slice(&mantissa.to_be_bytes());
        out
    }

    fn aiff(channels: u16, frames: u32, bits: u16, pcm: &[u8], aifc: Option<&[u8; 4]>) -> Vec<u8> {
        let mut comm = Bytes::new();
        comm.u16(channels);
        comm.u32(frames);
        comm.u16(bits);
        comm.add(&extended80_of(44100.0));
        if let Some(kind) = aifc {
            comm.add(kind);
            comm.add(&[0, 0]); // an empty compression name (pstring: length 0 + pad)
        }
        let mut ssnd = Bytes::new();
        ssnd.u32(0);
        ssnd.u32(0);
        ssnd.add(pcm);
        let mut body = Bytes::new();
        body.add(if aifc.is_some() { b"AIFC" } else { b"AIFF" });
        body.chunk(b"COMM", &comm.0);
        body.chunk(b"SSND", &ssnd.0);
        let mut form = Bytes::new();
        form.add(b"FORM");
        form.u32(body.0.len() as u32);
        form.add(&body.0);
        form.0
    }

    #[test]
    fn decodes_big_endian_pcm() {
        // 3 stereo frames of 16-bit
        let samples: [i16; 6] = [0, 1000, -1000, 2000, 32767, -32768];
        let mut pcm = Vec::new();
        for s in samples {
            pcm.extend_from_slice(&s.to_be_bytes());
        }
        let f = aiff(2, 3, 16, &pcm, None);
        assert!(is_aiff(&f));
        let d = decode(&f).expect("decodes");
        assert_eq!((d.num_channels(), d.frames(), d.sample_rate), (2, 3, 44100.0));
        assert_eq!(d.channels[0], [0.0, -1000.0 / 32768.0, 32767.0 / 32768.0]);
        assert_eq!(d.channels[1], [1000.0 / 32768.0, 2000.0 / 32768.0, -1.0]);
    }

    #[test]
    fn decodes_aifc_sowt_and_float() {
        let samples: [i16; 4] = [100, -200, 300, -400];
        let mut pcm = Vec::new();
        for s in samples {
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let d = decode(&aiff(2, 2, 16, &pcm, Some(b"sowt"))).expect("decodes");
        assert_eq!(d.channels[0], [100.0 / 32768.0, 300.0 / 32768.0]);
        assert_eq!(d.channels[1], [-200.0 / 32768.0, -400.0 / 32768.0]);

        let floats: [f32; 3] = [0.0, 0.5, -0.5];
        let mut pcm = Vec::new();
        for x in floats {
            pcm.extend_from_slice(&x.to_bits().to_be_bytes());
        }
        let d = decode(&aiff(1, 3, 32, &pcm, Some(b"fl32"))).expect("decodes");
        assert_eq!(d.channels[0], floats);
        assert!(d.uses_floating_point_data);
    }

    #[test]
    fn refuses_unknown_compression_and_other_files() {
        let d = decode(&aiff(1, 1, 16, &[0, 0], Some(b"GSM ")));
        assert!(d.is_none());
        assert!(!is_aiff(b"RIFF\0\0\0\0WAVE"));
        assert!(decode(b"FORM\0\0\0\0AIFF").is_none());
    }

    #[test]
    fn refuses_mace_and_gsm_documented() {
        // No MACE/GSM reference decoder is vendored in third_party, so these are refused outright
        // (REFUSED_COMPRESSIONS) instead of being mis-decoded as PCM.
        for kind in REFUSED_COMPRESSIONS {
            assert!(decode(&aiff(1, 4, 16, &[0u8; 8], Some(kind))).is_none(), "{kind:?}");
        }
        assert_eq!(REFUSED_COMPRESSIONS, [b"MAC3", b"MAC6", b"GSM "]);
    }

    /// 16-bit PCM WAV frames as floats (the ffmpeg reference decode of the IMA4 fixture).
    fn reference_wav(d: &[u8]) -> (usize, Vec<Vec<f32>>) {
        let mut channels = 0usize;
        let mut data = &d[0..0];
        let mut pos = 12usize;
        while pos + 8 <= d.len() {
            let id = &d[pos..pos + 4];
            let size = u32::from_le_bytes([d[pos + 4], d[pos + 5], d[pos + 6], d[pos + 7]]) as usize;
            let body = &d[pos + 8..pos + 8 + size];
            if id == b"fmt " {
                channels = u16::from_le_bytes([body[2], body[3]]) as usize;
            } else if id == b"data" {
                data = body;
            }
            pos += 8 + size + (size & 1);
        }
        let mut out = vec![Vec::new(); channels];
        for frame in data.chunks_exact(2 * channels) {
            for c in 0..channels {
                let at = c * 2;
                out[c].push(i16::from_le_bytes([frame[at], frame[at + 1]]) as f32 / 32768.0);
            }
        }
        (channels, out)
    }

    #[test]
    fn decodes_ima4_against_the_reference_decoder() {
        let d = decode(include_bytes!("../tests/fixtures/tone_ima4.aifc")).expect("IMA4 decodes");
        let (channels, expected) = reference_wav(include_bytes!("../tests/fixtures/tone_ima4_ref.wav"));
        assert_eq!(d.num_channels(), channels);
        assert_eq!(d.frames(), expected[0].len());
        for c in 0..channels {
            assert_eq!(d.channels[c], expected[c], "channel {c}");
        }
    }

    #[test]
    fn malformed_aiff_is_refused() {
        assert!(decode(&[]).is_none());
        assert!(decode(b"FORM").is_none());
        assert!(decode(b"FORM\0\0\0\0AIFF").is_none());
        // zero channels / zero frames
        assert!(decode(&aiff(0, 1, 16, &[0, 0], None)).is_none());
        assert!(decode(&aiff(1, 0, 16, &[0, 0], None)).is_none());
        // a COMM whose sample rate is zero
        let mut f = aiff(1, 1, 16, &[0, 0], None);
        f[28..38].fill(0);
        assert!(decode(&f).is_none());
        // a truncated COMM is refused
        let full = aiff(1, 4, 16, &[0u8; 8], None);
        for cut in [12, 16, 20, 28] {
            assert!(decode(&full[..cut.min(full.len())]).is_none(), "cut {cut}");
        }
        // a truncated SSND keeps only the frames that are actually there
        let d = decode(&full[..full.len() - 1]).expect("decodes the present bytes");
        assert!(d.frames() <= 4);
    }

    #[test]
    fn a_truncated_ssnd_skips_its_offset_header() {
        let mut comm = Bytes::new();
        comm.u16(1);
        comm.u32(4);
        comm.u16(16);
        comm.add(&extended80_of(44100.0));
        let mut ssnd = Bytes::new();
        ssnd.u32(0); // offset
        ssnd.u32(0); // block size
        ssnd.add(&[0x12, 0x34, 0x56, 0x78]); // 2 of the 4 declared frames
        let mut body = Bytes::new();
        body.add(b"AIFF");
        body.chunk(b"COMM", &comm.0);
        body.add(b"SSND");
        body.u32(1000); // declares more than the file holds
        body.add(&ssnd.0);
        let mut form = Bytes::new();
        form.add(b"FORM");
        form.u32(body.0.len() as u32);
        form.add(&body.0);
        let d = decode(&form.0).expect("decodes what is present");
        assert_eq!(d.frames(), 2);
        assert_eq!(d.channels[0][0], i16::from_be_bytes([0x12, 0x34]) as f32 / 32768.0);
    }

    #[test]
    fn skips_unknown_and_odd_chunks() {
        let mut comm = Bytes::new();
        comm.u16(1);
        comm.u32(2);
        comm.u16(16);
        comm.add(&extended80_of(44100.0));
        let mut ssnd = Bytes::new();
        ssnd.u32(0);
        ssnd.u32(0);
        ssnd.add(&[0, 1, 0, 2]);
        let mut body = Bytes::new();
        body.add(b"AIFF");
        body.chunk(b"ANNO", &[1, 2, 3]); // odd size, unknown
        body.chunk(b"COMM", &comm.0);
        body.chunk(b"XXXX", &[9; 5]);
        body.chunk(b"SSND", &ssnd.0);
        let mut form = Bytes::new();
        form.add(b"FORM");
        form.u32(body.0.len() as u32);
        form.add(&body.0);
        let d = decode(&form.0).expect("decodes around unknown / odd chunks");
        assert_eq!(d.frames(), 2);
    }

    #[test]
    fn decodes_real_aiff_and_aifc_files() {
        let big = decode(include_bytes!("../tests/fixtures/tone.aiff")).expect("AIFF decodes");
        let little = decode(include_bytes!("../tests/fixtures/tone_sowt.aifc")).expect("AIFC sowt decodes");
        assert_eq!(big.num_channels(), 2);
        assert_eq!(big.sample_rate, 44100.0);
        assert!(big.frames() > 0);
        assert!(big.channels.iter().flatten().any(|v| v.abs() > 0.1));
        // the same tone written big-endian (AIFF) and little-endian (AIFC sowt)
        assert_eq!(big.frames(), little.frames());
        for c in 0..2 {
            assert_eq!(big.channels[c], little.channels[c]);
        }
    }
}

//! Port of the resynthesis loader half of `src/core/HarmorResynth.{h,cpp}`
//! (round natives190kj): the analysis result types and `readWavMono`'s plain
//! RIFF/WAVE path (8/16/24/32-bit PCM and 32-bit float, channels mixed as FL
//! does, by mean). The sample analysis itself (`analyseResynthesis`) needs
//! FL's resampler (`core/FlResampler.h`, quality-6 windowed sinc), which is
//! not in this crate; the Ogg-in-WAV / WavPack branches of the loader are
//! likewise not ported and read as `None`. See `PORTING.md`.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResynthPlanes {
    pub cols: i32,
    pub rows: i32,
    pub stride: i32,
    pub hop: i32,
    /// analysis rate: 2048 · C0
    pub rate: f64,
    /// milliseconds per column
    pub ms_col: f64,
    /// pitch of harmonic 1 relative to C5, cents
    pub k148: f64,
    pub dur_ms: f64,
    /// the pixel law's reference (weighted magnitude maximum)
    pub k38: f32,
    /// frequency plane scale
    pub k104: f32,
    /// plane 0: pixels 0…255, cols × stride
    pub gain: Vec<f32>,
    /// plane 1 before its normalisation (the pitch track reads it)
    pub freq_raw: Vec<f32>,
    /// plane 1: frequency deviation, −1…1
    pub freq: Vec<f32>,
    /// phase advance of harmonic i over one column, cycles (stride entries)
    pub adv: Vec<f32>,
    /// plane 2: code + phase (2 + peak, 522 onset, 523 return, 524 peak)
    pub phase: Vec<f32>,
}

/// The part's resynthesis options (part misc +0x20/+0x24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResynthOptions {
    /// 0: harmonics of C2 (every 4th bin, Kaiser windows); 1: harmonics of C1
    pub mode: i32,
    /// soft knee: image +0x15c = (soft / 250)²
    pub soft: i32,
}

impl Default for ResynthOptions {
    fn default() -> Self {
        Self { mode: 0, soft: 250 }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleData {
    /// channels mixed as FL does (mean)
    pub mono: Vec<f32>,
    pub rate: f64,
}

/// Plain RIFF/WAVE reader (8/16/24/32-bit PCM, 32-bit float), channels mixed
/// as FL does. Ogg/WavPack payloads are not decoded here and return `None`.
pub fn read_wav_mono(b: &[u8]) -> Option<SampleData> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let u16 = |o: usize| (b[o] as u32) | ((b[o + 1] as u32) << 8);
    let u32v = |o: usize| {
        (b[o] as u32) | ((b[o + 1] as u32) << 8) | ((b[o + 2] as u32) << 16) | ((b[o + 3] as u32) << 24)
    };
    let (mut fmt, mut ch, mut bits) = (0i32, 0i32, 0i32);
    let mut rate = 0.0f64;
    let (mut data, mut data_len) = (0usize, 0usize);
    let mut o = 12usize;
    while o + 8 <= b.len() {
        let len = u32v(o + 4) as usize;
        if &b[o..o + 4] == b"fmt " && o + 8 + 16 <= b.len() {
            fmt = u16(o + 8) as i32;
            ch = u16(o + 10) as i32;
            rate = u32v(o + 12) as f64;
            bits = u16(o + 22) as i32;
            if fmt == 0xfffe && len >= 40 && o + 8 + 26 <= b.len() {
                fmt = u16(o + 8 + 24) as i32;
            }
        } else if &b[o..o + 4] == b"data" {
            data = o + 8;
            data_len = len.min(b.len() - data);
            break;
        }
        o += 8 + len + (len & 1);
    }
    if data == 0 || ch < 1 || rate <= 0.0 || (fmt != 1 && fmt != 3) {
        return None;
    }
    let bps = bits / 8;
    if !(1..=4).contains(&bps) || (fmt == 3 && bits != 32) {
        return None;
    }
    let frames = data_len / (bps as usize * ch as usize);
    let mut out = SampleData { mono: vec![0.0; frames], rate };
    for f in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch as usize {
            let o = data + (f * ch as usize + c) * bps as usize;
            let x = if fmt == 3 {
                f32::from_bits(u32v(o))
            } else if bps == 1 {
                ((b[o] as f32) - 128.0) / 128.0
            } else if bps == 2 {
                (u16(o) as i16 as f32) / 32768.0
            } else if bps == 3 {
                let v = (((b[o] as u32) << 8) | ((b[o + 1] as u32) << 16) | ((b[o + 2] as u32) << 24)) as i32 >> 8;
                (v as f32) / 8388608.0
            } else {
                ((u32v(o) as i32) as f64 / 2147483648.0) as f32
            };
            acc += x;
        }
        out.mono[f] = acc / ch as f32;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(fmt: u16, ch: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        let u32p = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        let u16p = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(b"RIFF");
        u32p(&mut b, 36 + data.len() as u32);
        b.extend_from_slice(b"WAVEfmt ");
        u32p(&mut b, 16);
        u16p(&mut b, fmt);
        u16p(&mut b, ch);
        u32p(&mut b, rate);
        u32p(&mut b, rate * ch as u32 * (bits as u32 / 8));
        u16p(&mut b, ch * (bits / 8));
        u16p(&mut b, bits);
        b.extend_from_slice(b"data");
        u32p(&mut b, data.len() as u32);
        b.extend_from_slice(data);
        b
    }

    #[test]
    fn reader_conversions() {
        // 16-bit mono
        let d16: Vec<u8> = [16384i16, -32768, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let s = read_wav_mono(&wav(1, 1, 44100, 16, &d16)).unwrap();
        assert_eq!(s.rate, 44100.0);
        assert_eq!(s.mono, vec![0.5, -1.0, 0.0]);
        // 8-bit
        let s = read_wav_mono(&wav(1, 1, 8000, 8, &[255, 128, 0])).unwrap();
        assert!((s.mono[0] - 127.0 / 128.0).abs() < 1e-7);
        assert_eq!(s.mono[1], 0.0);
        assert_eq!(s.mono[2], -1.0);
        // 24-bit: ((0x40<<24) >> 8) = 0x400000 -> 0x400000/8388608 = 0.5
        let s = read_wav_mono(&wav(1, 1, 8000, 24, &[0x00, 0x00, 0x40])).unwrap();
        assert!((s.mono[0] - 0.5).abs() < 1e-9, "{}", s.mono[0]);
        // 32-bit
        let d32 = (1i32 << 30).to_le_bytes();
        let s = read_wav_mono(&wav(1, 1, 8000, 32, &d32)).unwrap();
        assert!((s.mono[0] - 0.5).abs() < 1e-7);
        // float32
        let s = read_wav_mono(&wav(3, 1, 48000, 32, &(-0.25f32).to_le_bytes())).unwrap();
        assert_eq!(s.mono, vec![-0.25]);
        assert_eq!(s.rate, 48000.0);
    }

    #[test]
    fn reader_mixes_stereo_as_mean() {
        // mirrors natives190kj: right channel is v/2 (integer halved), mean = (v + v/2)/2
        let mut data = Vec::new();
        for v in [10000i16, -20000, 30000] {
            data.extend_from_slice(&v.to_le_bytes());
            data.extend_from_slice(&(v / 2).to_le_bytes());
        }
        let st = read_wav_mono(&wav(1, 2, 44100, 16, &data)).unwrap();
        for (i, v) in [10000i16, -20000, 30000].iter().enumerate() {
            let expect = ((*v as f32 / 32768.0) + ((*v / 2) as f32 / 32768.0)) * 0.5;
            assert!((st.mono[i] - expect).abs() < 1e-7, "{} vs {expect}", st.mono[i]);
        }
    }

    #[test]
    fn reader_rejects_garbage_and_truncations() {
        assert!(read_wav_mono(b"RIFF").is_none());
        assert!(read_wav_mono(&[]).is_none());
        assert!(read_wav_mono(b"wvpk-not-decoded-here").is_none());
        // sine identity from the C++ builder (220 Hz, mono, 16-bit): peak near 0.7
        let fs = 44100u32;
        let mut data = Vec::new();
        for i in 0..4410i32 {
            let y = (2.0 * std::f64::consts::PI * 220.0 * i as f64 / fs as f64).sin();
            data.extend_from_slice(&((y * 0.7 * 32767.0).round() as i16).to_le_bytes());
        }
        let s = read_wav_mono(&wav(1, 1, fs, 16, &data)).unwrap();
        assert_eq!(s.mono.len(), 4410);
        let peak = s.mono.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!((peak - 0.7).abs() < 0.01, "{peak}");
    }
}

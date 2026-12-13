//! Morphine's noise sample player: a WAV reader (mono/stereo, 16-bit or float), the sample the state names.
//! Port of the `NoiseSample` / `loadNoise` part of `src/core/Morphine.cpp`.

use std::fs;

pub struct NoiseSample {
    pub data: [Vec<f32>; 2], // per channel, length + 4 zeros
    pub ch: i32,
    pub len: i32,
    pub ls: i32,
    pub le: i32,
    pub sr: f64,
}

impl Default for NoiseSample {
    fn default() -> Self {
        Self { data: [Vec::new(), Vec::new()], ch: 1, len: 0, ls: 0, le: 0, sr: 44100.0 }
    }
}

/// Reads the WAV at `path` (backslashes as slashes if it is not found); `None` when unreadable or empty.
pub fn load_noise(path: &str) -> Option<NoiseSample> {
    if path.is_empty() {
        return None;
    }
    let mut b = fs::read(path).ok();
    if b.is_none() && path.contains('\\') {
        b = fs::read(path.replace('\\', "/")).ok();
    }
    let b = b?;
    let u32_at = |o: usize| -> u32 {
        if o + 4 > b.len() {
            return 0;
        }
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    };
    let mut i = 12usize;
    let mut tag = 0i32;
    let mut ch = 0i32;
    let mut bits = 0i32;
    let mut sr = 0u32;
    let mut data: Option<usize> = None;
    let mut data_size = 0usize;
    let mut has_loop = false;
    let mut loop0 = 0u32;
    let mut loop1 = 0u32;
    while b.len() >= 8 && i < b.len() - 8 {
        let n = u32_at(i + 4) as usize;
        if &b[i..i + 4] == b"fmt " && i + 24 <= b.len() {
            tag = b[i + 8] as i32 | (b[i + 9] as i32) << 8;
            ch = b[i + 10] as i32 | (b[i + 11] as i32) << 8;
            sr = u32_at(i + 12);
            bits = b[i + 22] as i32 | (b[i + 23] as i32) << 8;
        }
        if &b[i..i + 4] == b"data" {
            data = Some(i + 8);
            data_size = n.min(b.len().saturating_sub(i + 8));
        }
        if &b[i..i + 4] == b"smpl" && n >= 60 && i + 8 + 52 <= b.len() && u32_at(i + 8 + 28) != 0 {
            has_loop = true;
            loop0 = u32_at(i + 8 + 44);
            loop1 = u32_at(i + 8 + 48);
        }
        i = i.wrapping_add(8).wrapping_add(n).wrapping_add(n & 1);
    }
    let dstart = data?;
    if !(1..=2).contains(&ch) || !(tag == 3 || bits == 16) {
        return None;
    }
    let mut s = NoiseSample::default();
    let width: usize = if tag == 3 { 4 } else { 2 };
    let frames = data_size / (width * ch as usize);
    s.ch = ch;
    s.len = frames as i32;
    s.sr = sr as f64;
    for c in 0..ch as usize {
        s.data[c] = vec![0.0; frames + 4];
        for k in 0..frames {
            let p = dstart + (k * ch as usize + c) * width;
            if tag == 3 {
                s.data[c][k] = f32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
            } else {
                let v = i16::from_le_bytes([b[p], b[p + 1]]);
                s.data[c][k] = (v as f64 / 32768.0) as f32;
            }
        }
    }
    s.ls = if has_loop { loop0 as i32 } else { 0 };
    s.le = if has_loop { loop1 as i32 } else { frames as i32 };
    if frames > 0 { Some(s) } else { None }
}

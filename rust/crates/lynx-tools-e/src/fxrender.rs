//! Pure-logic core of `fxrender` (ported from `tools/fxrender.cpp`):
//! WAV I/O, parameter text lookup, effect kind resolution, tick-boundary splitting, and offline rendering.

use std::path::Path;

use lynx_core::song::meter::PPQ;
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_dsp::effects::Effect;
use lynx_effect_registry::{all_kinds, effect_name, format_effect_param};

/// Stereo audio buffer at a fixed sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    pub rate: i32,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Default for Audio {
    fn default() -> Self {
        Self { rate: 48000, l: Vec::new(), r: Vec::new() }
    }
}

/// Options governing offline effect rendering.
#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// Sample rate override; `<= 0.0` uses the input WAV's sample rate.
    pub rate: f64,
    /// Maximum processing block size in samples.
    pub block: usize,
    /// Pre-roll silence duration in seconds.
    pub settle: f64,
    /// Whether to report song position before each block.
    pub song_pos: bool,
    /// Whether song position also advances during settle silence.
    pub settle_song: bool,
    /// Sample offset at the file's first sample.
    pub song_offset: f64,
    /// Tick-splitting grid in PPQ (`<= 0.0` disables tick splitting).
    pub tick_ppq: f64,
    /// Tick rounding mode: `0` = floor, `1` = round, `2` = ceil.
    pub tick_mode: i32,
    /// Apply `slot.mix` dry/wet blend when `< 0.999`.
    pub slot_mix: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            rate: 0.0,
            block: 512,
            settle: 0.5,
            song_pos: false,
            settle_song: false,
            song_offset: 0.0,
            tick_ppq: 0.0,
            tick_mode: 0,
            slot_mix: false,
        }
    }
}

/// Parses a RIFF WAVE byte slice (16/24/32-bit PCM or 32-bit IEEE float, mono or stereo).
pub fn read_wav_bytes(d: &[u8]) -> Option<Audio> {
    if d.len() < 12 || &d[0..4] != b"RIFF" {
        return None;
    }
    let mut rate = 48000i32;
    let mut format = 0u16;
    let mut channels = 0usize;
    let mut bits = 0usize;
    let mut i = 12usize;
    while i + 8 <= d.len() {
        let size = u32::from_le_bytes([d[i + 4], d[i + 5], d[i + 6], d[i + 7]]) as usize;
        let tag = &d[i..i + 4];
        if tag == b"fmt " && i + 24 <= d.len() {
            let fmt = u16::from_le_bytes([d[i + 8], d[i + 9]]);
            let ch = u16::from_le_bytes([d[i + 10], d[i + 11]]);
            let sr = u32::from_le_bytes([d[i + 12], d[i + 13], d[i + 14], d[i + 15]]);
            let bps = u16::from_le_bytes([d[i + 22], d[i + 23]]);
            format = if fmt == 0xFFFE { if bps == 32 { 3 } else { 1 } } else { fmt };
            channels = ch as usize;
            bits = bps as usize;
            rate = sr as i32;
        } else if tag == b"data" && channels > 0 {
            let width = bits / 8;
            if width == 0 {
                return None;
            }
            let p = &d[i + 8..];
            let bytes = size.min(p.len());
            let frames = bytes / (width * channels);
            let mut l = vec![0.0f32; frames];
            let mut r = vec![0.0f32; frames];
            for n in 0..frames {
                for c in 0..channels.min(2) {
                    let off = (n * channels + c) * width;
                    let s = &p[off..off + width];
                    let v = if format == 3 && width == 4 {
                        f32::from_le_bytes([s[0], s[1], s[2], s[3]])
                    } else if width == 2 {
                        i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0
                    } else if width == 3 {
                        let raw = ((s[0] as u32) << 8) | ((s[1] as u32) << 16) | ((s[2] as u32) << 24);
                        ((raw as i32) >> 8) as f32 / 8388608.0
                    } else if width == 4 {
                        (i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 / 2147483648.0) as f32
                    } else {
                        0.0
                    };
                    if c == 0 {
                        l[n] = v;
                    } else {
                        r[n] = v;
                    }
                }
            }
            if channels == 1 {
                r.copy_from_slice(&l);
            }
            return Some(Audio { rate, l, r });
        }
        let step = 8usize.saturating_add(size).saturating_add(size & 1);
        i = match i.checked_add(step) {
            Some(next) if next > i => next,
            _ => break,
        };
    }
    None
}

/// Reads a WAV file from disk.
pub fn read_wav(path: &Path) -> Option<Audio> {
    let bytes = std::fs::read(path).ok()?;
    read_wav_bytes(&bytes)
}

/// Encodes stereo `Audio` as a 32-bit IEEE float RIFF WAVE byte buffer.
pub fn write_wav_bytes(a: &Audio) -> Vec<u8> {
    let frames = a.l.len().min(a.r.len()) as u32;
    let data = frames * 8;
    let rate = a.rate.max(1) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 8).to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for n in 0..frames as usize {
        out.extend_from_slice(&a.l[n].to_le_bytes());
        out.extend_from_slice(&a.r[n].to_le_bytes());
    }
    out
}

/// Writes stereo `Audio` to disk as a 32-bit float WAV.
pub fn write_wav(path: &Path, a: &Audio) -> std::io::Result<()> {
    std::fs::write(path, write_wav_bytes(a))
}

/// Parses a leading floating-point number (matching C `strtod`), scaling by 1000 for `"k"` / `"K"` suffixes
/// such as `"1.2 k"` or `"1.2 kHz"`.
pub fn numeric_text(t: &str) -> Option<f64> {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'+') {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let mut has_digits = false;
    while i < b.len() && b[i].is_ascii_digit() {
        has_digits = true;
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            has_digits = true;
            i += 1;
        }
    }
    if !has_digits {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    let mut v: f64 = t[start..i].parse().ok()?;
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    if i < b.len() && (b[i] == b'k' || b[i] == b'K') {
        v *= 1000.0;
    }
    Some(v)
}

/// Finds the normalized `0.0..=1.0` parameter value whose formatted text best matches `want`.
/// Numeric targets pick the closest numeric text across 20,001 steps; non-numeric targets match case-insensitively.
pub fn value_for_text(kind: EffectKind, param: usize, want: &str) -> Option<f32> {
    let target = numeric_text(want);
    let mut best = -1.0f32;
    let mut best_err = f64::INFINITY;
    let want_lower = want.to_ascii_lowercase();
    // Enum / composite parameters: the registry's texts are sampled at v = 0, .25, .5, .75, 1
    // (format_effect_param's shortcut). Prefer those sample points so a switch such as "on"
    // resolves at its real 0.5 threshold instead of the first interpolated step that reads "on".
    if target.is_none() && lynx_effect_registry::param_min(kind, param).is_none() {
        for k in 0..=4 {
            let v = k as f32 / 4.0;
            if format_effect_param(kind, param, v, 120.0).eq_ignore_ascii_case(want) {
                return Some(v);
            }
        }
    }
    const STEPS: i32 = 20_000;
    for k in 0..=STEPS {
        let v = k as f32 / STEPS as f32;
        let text = format_effect_param(kind, param, v, 120.0);
        if let Some(target_val) = target {
            if let Some(got) = numeric_text(&text) {
                let err = (got - target_val).abs();
                if err < best_err {
                    best_err = err;
                    best = v;
                }
            }
        } else if text.to_ascii_lowercase() == want_lower {
            return Some(v);
        }
    }
    if best >= 0.0 { Some(best) } else { None }
}

/// Resolves an effect by case-insensitive name or numeric `EffectKind` index.
pub fn resolve_effect_kind(want: &str) -> Option<EffectKind> {
    let mut found = None;
    for k in all_kinds() {
        if effect_name(k).eq_ignore_ascii_case(want) || (k as usize).to_string() == want {
            found = Some(k);
        }
    }
    found
}

/// Computes the sample index of tick `k` given `tick_len`, `song_offset`, and rounding `tick_mode`.
pub fn tick_at(k: i64, tick_len: f64, song_offset: f64, tick_mode: i32) -> i64 {
    let t = (k as f64) * tick_len - song_offset;
    match tick_mode {
        0 => t.floor() as i64,
        1 => (t + 0.5).floor() as i64,
        _ => t.ceil() as i64,
    }
}

/// Processes `input` through `fx` with the given `slot` and `opts`, returning `(output, all_finite)`.
pub fn render_audio(
    fx: &mut dyn Effect,
    slot: &EffectSlot,
    input: &Audio,
    opts: &RenderOptions,
) -> (Audio, bool) {
    let sr = if opts.rate > 0.0 { opts.rate } else { input.rate as f64 };
    let block = opts.block.max(1);
    fx.prepare(sr);
    fx.reset();

    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let settle_n = (opts.settle * sr) as i32;
    let mut left = settle_n;
    while left > 0 {
        let n = (block as i32).min(left) as usize;
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        if opts.song_pos && opts.settle_song {
            let pos = ((settle_n - left) as f64 - settle_n as f64 + opts.song_offset) / sr * 2.0 * PPQ as f64;
            fx.set_song_position(pos);
        }
        fx.process(&mut l[..n], &mut r[..n], n, &slot.params, 120.0);
        left -= n as i32;
    }

    let mut out = Audio { rate: sr as i32, l: input.l.clone(), r: input.r.clone() };
    let tick_len = if opts.tick_ppq > 0.0 { sr * 0.5 / opts.tick_ppq } else { 0.0 };
    let mut at = 0usize;
    let total = out.l.len().min(out.r.len());
    while at < total {
        let mut n = block.min(total - at);
        if tick_len > 0.0 {
            let mut k = ((at as f64 + opts.song_offset) / tick_len).floor() as i64;
            while tick_at(k, tick_len, opts.song_offset, opts.tick_mode) <= at as i64 {
                k += 1;
            }
            let next_tick = tick_at(k, tick_len, opts.song_offset, opts.tick_mode);
            n = n.min((next_tick - at as i64).max(1) as usize);
        }
        if opts.song_pos {
            fx.set_song_position((at as f64 + opts.song_offset) / sr * 2.0 * PPQ as f64);
        }
        if opts.slot_mix && slot.mix < 0.999 {
            let dl = out.l[at..at + n].to_vec();
            let dr = out.r[at..at + n].to_vec();
            fx.process(&mut out.l[at..at + n], &mut out.r[at..at + n], n, &slot.params, 120.0);
            for k in 0..n {
                out.l[at + k] = dl[k] + (out.l[at + k] - dl[k]) * slot.mix;
                out.r[at + k] = dr[k] + (out.r[at + k] - dr[k]) * slot.mix;
            }
        } else {
            fx.process(&mut out.l[at..at + n], &mut out.r[at..at + n], n, &slot.params, 120.0);
        }
        at += n;
    }

    let finite = out.l.iter().chain(out.r.iter()).all(|x| x.is_finite());
    (out, finite)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pcm_wav(channels: u16, bits: u16, rate: u32, data: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        let data_len = data.len() as u32;
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * channels as u32 * (bits as u32 / 8)).to_le_bytes());
        v.extend_from_slice(&(channels * (bits / 8)).to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn wav_float_roundtrip() {
        let orig = Audio { rate: 44100, l: vec![0.0, 0.5, -0.25, 1.0], r: vec![-1.0, 0.25, 0.0, -0.5] };
        let bytes = write_wav_bytes(&orig);
        let back = read_wav_bytes(&bytes).expect("valid float wav");
        assert_eq!(back, orig);
    }

    #[test]
    fn wav_pcm_16_24_32_and_mono() {
        // 16-bit mono -> stereo duplication
        let mut pcm16 = Vec::new();
        pcm16.extend_from_slice(&16384i16.to_le_bytes());
        pcm16.extend_from_slice(&(-16384i16).to_le_bytes());
        let a16 = read_wav_bytes(&make_pcm_wav(1, 16, 48000, &pcm16)).unwrap();
        assert_eq!(a16.rate, 48000);
        assert_eq!(a16.l, vec![0.5, -0.5]);
        assert_eq!(a16.r, a16.l);

        // 24-bit stereo
        let s_pos: i32 = 4_194_304; // 0.5 * 2^23
        let s_neg: i32 = -4_194_304;
        let mut pcm24 = Vec::new();
        pcm24.extend_from_slice(&s_pos.to_le_bytes()[..3]);
        pcm24.extend_from_slice(&s_neg.to_le_bytes()[..3]);
        let a24 = read_wav_bytes(&make_pcm_wav(2, 24, 96000, &pcm24)).unwrap();
        assert_eq!(a24.rate, 96000);
        assert!((a24.l[0] - 0.5).abs() < 1e-6);
        assert!((a24.r[0] + 0.5).abs() < 1e-6);

        // 32-bit PCM stereo
        let mut pcm32 = Vec::new();
        pcm32.extend_from_slice(&(1_073_741_824i32).to_le_bytes());
        pcm32.extend_from_slice(&(-1_073_741_824i32).to_le_bytes());
        let a32 = read_wav_bytes(&make_pcm_wav(2, 32, 44100, &pcm32)).unwrap();
        assert!((a32.l[0] - 0.5).abs() < 1e-6);
        assert!((a32.r[0] + 0.5).abs() < 1e-6);
    }

    #[test]
    fn numeric_text_parses_numbers_and_k_suffix() {
        assert_eq!(numeric_text("  +12.5 dB"), Some(12.5));
        assert_eq!(numeric_text("-18.0 dB"), Some(-18.0));
        assert_eq!(numeric_text("1.2 kHz"), Some(1200.0));
        assert_eq!(numeric_text("2.5K"), Some(2500.0));
        assert_eq!(numeric_text("off"), None);
    }

    #[test]
    fn resolve_kind_by_name_and_index() {
        assert_eq!(resolve_effect_kind("eq"), Some(EffectKind::Eq));
        assert_eq!(resolve_effect_kind("Stereo Shaper"), Some(EffectKind::StereoShaper));
        let idx = (EffectKind::FlPhaseInverter as usize).to_string();
        assert_eq!(resolve_effect_kind(&idx), Some(EffectKind::FlPhaseInverter));
        assert_eq!(resolve_effect_kind("no-such-effect"), None);
    }

    #[test]
    fn value_for_text_finds_numeric_and_enum_matches() {
        // Compressor: param 0 is Threshold (-60 dB .. 0 dB)
        let v = value_for_text(EffectKind::Compressor, 0, "-30 dB").unwrap();
        assert!((v - 0.5).abs() < 0.01);
        // Compressor: param 5 is Auto gain (off / on)
        let on = value_for_text(EffectKind::Compressor, 5, "on").unwrap();
        assert!(on >= 0.5);
    }

    #[test]
    fn tick_at_modes() {
        // tick_len = 100.25, k = 1, offset = 0.0 -> 100.25
        assert_eq!(tick_at(1, 100.25, 0.0, 0), 100);
        assert_eq!(tick_at(1, 100.25, 0.0, 1), 100);
        assert_eq!(tick_at(1, 100.25, 0.0, 2), 101);
        // 100.75 -> floor 100, round 101, ceil 101
        assert_eq!(tick_at(1, 100.75, 0.0, 0), 100);
        assert_eq!(tick_at(1, 100.75, 0.0, 1), 101);
        assert_eq!(tick_at(1, 100.75, 0.0, 2), 101);
    }
}

//! `bankaudit` pure logic: port of the preset-file parsing, note scheduling, level / spectrum
//! figures and 16-bit WAV output of `tools/bankaudit.cpp`, plus the buildability check through
//! `lynx-pluginmodel`'s `bankstates::channel_for` (the C++ `bankstates::channelFor`).
//!
//! The `bankaudit` binary drives the ported `Instrument`s where they exist (fruitkick, drumaxx,
//! drumsynth); plucked, drumpad and sakura still have no `Instrument` port. Everything in this
//! module — parsing, figures, formatting, WAV bytes — keeps the C++ operation order, so a
//! rendered buffer gets the same report line as the C++ tool.

use crate::bench::{atoi, atof};

/// The C++ `split`: `std::getline` tokens, so a trailing delimiter makes no empty last token
/// and an empty string makes no token at all.
pub fn split(s: &str, delim: char) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        if c == delim {
            out.push(s[start..i].to_string());
            start = i + delim.len_utf8();
        }
    }
    if start < s.len() {
        out.push(s[start..].to_string());
    }
    out
}

/// One `presets.txt` line: `<kind>|<category>|<name>|<notes>|<v0,v1,...>`.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetEntry {
    pub kind: String,
    pub category: String,
    pub name: String,
    pub notes_text: String,
    pub values: Vec<f32>,
}

/// Parses one line, or `None` when it has fewer than the five `|` fields (the C++ `continue`).
/// Empty value tokens are dropped, as in the C++.
pub fn parse_preset_line(line: &str) -> Option<PresetEntry> {
    let f = split(line, '|');
    if f.len() < 5 {
        return None;
    }
    let values = split(&f[4], ',')
        .iter()
        .filter(|v| !v.is_empty())
        .map(|v| atof(v) as f32)
        .collect();
    Some(PresetEntry {
        kind: f[0].clone(),
        category: f[1].clone(),
        name: f[2].clone(),
        notes_text: f[3].clone(),
        values,
    })
}

/// Every entry of a `presets.txt`: empty lines and `#` comments are skipped.
pub fn parse_presets(text: &str) -> Vec<PresetEntry> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(parse_preset_line)
        .collect()
}

/// Whether the C++ could build a channel for this entry: `bankstates::channelFor` with no name.
pub fn buildable(entry: &PresetEntry) -> bool {
    lynx_pluginmodel::bankstates::channel_for(&entry.kind, &entry.values, "").is_some()
}

/// The `%-28s  (cannot build)` line for an entry whose channel cannot be built.
pub fn cannot_build_line(name: &str) -> String {
    format!("{name:<28}  (cannot build)\n")
}

/// One note of a preset: `key:vel:sec[@start]`; velocity defaults to 100, length to 0.4 s,
/// and start times step 0.6 s unless `@t` is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuditNote {
    pub key: i32,
    pub vel: f32,
    pub len: f64,
    pub at: f64,
}

pub fn parse_notes(s: &str) -> Vec<AuditNote> {
    let mut notes = Vec::new();
    let mut t = 0.0f64;
    for token in split(s, ';') {
        if token.is_empty() {
            // the C++ reads kv[0] unconditionally: an empty token is a crash there, not a note
            continue;
        }
        let parts = split(&token, '@');
        let kv = split(&parts[0], ':');
        let n = AuditNote {
            key: atoi(&kv[0]),
            vel: if kv.len() > 1 { atof(&kv[1]) as f32 / 127.0 } else { 100.0 / 127.0 },
            len: if kv.len() > 2 { atof(&kv[2]) } else { 0.4 },
            at: if parts.len() > 1 { atof(&parts[1]) } else { t },
        };
        t = n.at + 0.6;
        notes.push(n);
    }
    notes
}

/// Total render frames: `(end + 4) * rate` with `end` the last note end.
pub fn render_length_frames(notes: &[AuditNote], rate: i32) -> usize {
    let mut end = 0.0f64;
    for n in notes {
        end = end.max(n.at + n.len);
    }
    ((end + 4.0) * rate as f64) as usize
}

/// A note event fired inside one render block `[t0, t1)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteEvent {
    On { key: i32, vel: f32 },
    Off { key: i32 },
}

/// The events of one block, in the C++ order: per note, its on before its off.
pub fn events_in_block(notes: &[AuditNote], t0: f64, t1: f64) -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for n in notes {
        if n.at >= t0 && n.at < t1 {
            out.push(NoteEvent::On { key: n.key, vel: n.vel });
        }
        if n.at + n.len >= t0 && n.at + n.len < t1 {
            out.push(NoteEvent::Off { key: n.key });
        }
    }
    out
}

/// Average magnitude spectrum of 4096-point Hann frames over the first second, spectral
/// centroid in Hz: the C++ iterative radix-2 FFT, bin for bin.
pub fn centroid(x: &[f32], rate: i32) -> f64 {
    const N: usize = 4096;
    let mut mag = vec![0.0f64; N / 2];
    let mut a = vec![(0.0f64, 0.0f64); N];
    let mut start = 0usize;
    while start + N <= x.len() && (start as i32) < rate {
        for i in 0..N {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (N - 1) as f64).cos();
            a[i] = (x[start + i] as f64 * w, 0.0);
        }
        // bit reversal
        let mut j = 0usize;
        for i in 1..N {
            let mut bit = N >> 1;
            while j & bit != 0 {
                j &= !bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                a.swap(i, j);
            }
        }
        let mut len = 2usize;
        while len <= N {
            let w = (-2.0 * std::f64::consts::PI / len as f64).cos() ;
            let wi = (-2.0 * std::f64::consts::PI / len as f64).sin();
            let mut i = 0;
            while i < N {
                let (mut wr, mut wim) = (1.0f64, 0.0f64);
                for k in 0..len / 2 {
                    let u = a[i + k];
                    let v0 = a[i + k + len / 2];
                    let v = (v0.0 * wr - v0.1 * wim, v0.0 * wim + v0.1 * wr);
                    a[i + k] = (u.0 + v.0, u.1 + v.1);
                    a[i + k + len / 2] = (u.0 - v.0, u.1 - v.1);
                    let nwr = wr * w - wim * wi;
                    wim = wr * wi + wim * w;
                    wr = nwr;
                }
                i += len;
            }
            len <<= 1;
        }
        for k in 0..N / 2 {
            mag[k] += a[k].0.hypot(a[k].1);
        }
        start += N / 2;
    }
    let (mut s, mut w) = (0.0f64, 0.0f64);
    for k in 1..N / 2 {
        s += mag[k];
        w += mag[k] * k as f64 * rate as f64 / N as f64;
    }
    if s > 0.0 { w / s } else { 0.0 }
}

/// Strongest spectral peak below 2 kHz in the first 0.3 s: the C++ 1.01-ratio DFT sweep.
pub fn body_pitch(x: &[f32], rate: i32) -> f64 {
    let n = (x.len() as i32).min((0.3 * rate as f64) as i32).max(0) as usize;
    let (mut best, mut best_f) = (0.0f64, 0.0f64);
    let mut f = 30.0f64;
    while f < 2000.0 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x[..n].iter().enumerate() {
            let ph = 2.0 * std::f64::consts::PI * f * i as f64 / rate as f64;
            re += v as f64 * ph.cos();
            im += v as f64 * ph.sin();
        }
        let m = re * re + im * im;
        if m > best {
            best = m;
            best_f = f;
        }
        f *= 1.01;
    }
    best_f
}

/// The figures of one rendered preset, exactly as the C++ computes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuditStats {
    pub peak: f32,
    pub peak_db: f64,
    pub rms_db: f64,
    /// last frame above `peak * 0.001` (float multiply, as in the C++)
    pub last: usize,
    pub centroid_hz: f64,
    pub body_hz: f64,
    pub width: f64,
    pub finite: bool,
    pub problem: bool,
}

pub fn analyse(l: &[f32], r: &[f32], rate: i32) -> AuditStats {
    let total = l.len().min(r.len());
    let (l, r) = (&l[..total], &r[..total]);
    let (mut peak, mut sum, mut finite) = (0.0f32, 0.0f64, true);
    for i in 0..total {
        let a = l[i].abs().max(r[i].abs());
        finite = finite && a.is_finite();
        peak = peak.max(a);
        if (i as i32) < rate {
            sum += 0.5 * (l[i] as f64 * l[i] as f64 + r[i] as f64 * r[i] as f64);
        }
    }
    let mut last = 0usize;
    let threshold = peak * 0.001f32;
    for i in 0..total {
        if l[i].abs().max(r[i].abs()) > threshold {
            last = i;
        }
    }
    let mono: Vec<f32> = (0..total).map(|i| 0.5f32 * (l[i] + r[i])).collect();
    let (mut side, mut mid) = (0.0f64, 0.0f64);
    for i in 0..total {
        side += (0.5 * (l[i] as f64 - r[i] as f64)).powi(2);
        mid += mono[i] as f64 * mono[i] as f64;
    }
    let peak_db = 20.0 * (peak.max(1e-9f32) as f64).log10();
    let rms_db = 10.0 * (sum / rate as f64).max(1e-18).log10();
    AuditStats {
        peak,
        peak_db,
        rms_db,
        last,
        centroid_hz: centroid(&mono, rate),
        body_hz: body_pitch(&mono, rate),
        width: if mid > 0.0 { (side / mid).sqrt() } else { 0.0 },
        finite,
        problem: !finite || peak_db > -0.5 || peak_db < -30.0,
    }
}

/// The report line for one rendered preset (the C++ `printf` layout, newline included).
pub fn report_line(category: &str, name: &str, stats: &AuditStats, rate: i32) -> String {
    format!(
        "{category:<12} {name:<28} peak {:6.1}  rms {:6.1}  len {:5.2} s  centroid {:6.0} Hz  body {:6.0} Hz  width {:4.2}{}\n",
        stats.peak_db,
        stats.rms_db,
        stats.last as f64 / rate as f64,
        stats.centroid_hz,
        stats.body_hz,
        stats.width,
        if stats.problem { "  <-- CHECK" } else { "" },
    )
}

/// Frames kept in the optional WAV dump: `min(total, last + rate / 10)`.
pub fn wav_trimmed_len(total: usize, last: usize, rate: i32) -> usize {
    total.min(last + (rate / 10) as usize)
}

/// The WAV dump file name: `<kind>-<name>` with every non-alphanumeric (except `-`) as `_`.
pub fn wav_file_name(kind: &str, name: &str) -> String {
    let mut file = format!("{kind}-{name}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect::<String>();
    file.push_str(".wav");
    file
}

/// The 16-bit stereo PCM WAV bytes: the C++ header, samples `lround(clamp(x,-1,1) * 32767)`.
pub fn write_wav16(l: &[f32], r: &[f32], rate: i32) -> Vec<u8> {
    let n = l.len().min(r.len()) as u32;
    let mut out = Vec::with_capacity(44 + 4 * n as usize);
    let mut u32le = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    let mut u16le = |out: &mut Vec<u8>, v: u16| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(b"RIFF");
    u32le(&mut out, 36 + n * 4);
    out.extend_from_slice(b"WAVEfmt ");
    u32le(&mut out, 16);
    u16le(&mut out, 1);
    u16le(&mut out, 2);
    u32le(&mut out, rate as u32);
    u32le(&mut out, (rate as u32) * 4);
    u16le(&mut out, 4);
    u16le(&mut out, 16);
    out.extend_from_slice(b"data");
    u32le(&mut out, n * 4);
    for i in 0..n as usize {
        for x in [l[i], r[i]] {
            let s = (x.clamp(-1.0, 1.0) * 32767.0f32).round() as i16;
            u16le(&mut out, s as u16);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_matches_getline() {
        assert_eq!(split("", '|'), Vec::<String>::new());
        assert_eq!(split("a|b|", '|'), vec!["a", "b"]);
        assert_eq!(split("|", '|'), vec![""]);
        assert_eq!(split("a,,b", ','), vec!["a", "", "b"]);
        assert_eq!(split("abc", ','), vec!["abc"]);
    }

    #[test]
    fn preset_lines() {
        let e = parse_preset_line("fruitkick|kicks|Deep|60:100:0.5@1.0|100,-500,70,130,20,5").unwrap();
        assert_eq!((e.kind.as_str(), e.category.as_str(), e.name.as_str()), ("fruitkick", "kicks", "Deep"));
        assert_eq!(e.values, vec![100.0, -500.0, 70.0, 130.0, 20.0, 5.0]);
        assert!(parse_preset_line("too|few|fields").is_none());
        let text = "# comment\n\nplucked|keys|P|60|200,30,1,0,1\nbad|line\n";
        let all = parse_presets(text);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "P");
    }

    #[test]
    fn buildable_uses_bankstates() {
        // the C++ `channelFor` gates: fruitkick needs 6 values, plucked 5, unknown kinds never build
        let kick = parse_preset_line("fruitkick|k|N|60|1,2,3,4,5,6").unwrap();
        assert!(buildable(&kick));
        let short = parse_preset_line("fruitkick|k|N|60|1").unwrap();
        assert!(!buildable(&short));
        let other = parse_preset_line("nosuch|k|N|60|1,2,3,4,5,6").unwrap();
        assert!(!buildable(&other));
        let sakura = parse_preset_line(&format!("sakura|k|N|60|{}", vec!["0.5"; 114].join(","))).unwrap();
        assert!(buildable(&sakura));
    }

    #[test]
    fn notes_defaults_and_spacing() {
        let notes = parse_notes("60;62:64;64:127:0.9@2.0;65");
        assert_eq!(notes.len(), 4);
        assert_eq!((notes[0].key, notes[0].len, notes[0].at), (60, 0.4, 0.0));
        assert!((notes[0].vel - 100.0 / 127.0).abs() < 1e-7);
        assert!((notes[1].vel - 64.0 / 127.0).abs() < 1e-7);
        assert!((notes[1].at - 0.6).abs() < 1e-12);
        assert_eq!((notes[2].len, notes[2].at), (0.9, 2.0));
        assert!((notes[3].at - 2.6).abs() < 1e-12); // spacing resumes from the @t note
        assert_eq!(render_length_frames(&notes, 48000), ((2.6 + 0.4 + 4.0) * 48000.0) as usize);
        assert_eq!(render_length_frames(&[], 48000), 4 * 48000);
    }

    #[test]
    fn block_events_at_boundaries() {
        let notes = parse_notes("60:100:0.5@0.25;62:100:0.5@1.0");
        // [0,0.5): on of 60 only (its off at 0.75 is later)
        assert_eq!(events_in_block(&notes, 0.0, 0.5), vec![NoteEvent::On { key: 60, vel: 100.0 / 127.0 }]);
        // [0.5,1.0): off of 60 only; 62 starts exactly at t1=1.0, excluded
        assert_eq!(events_in_block(&notes, 0.5, 1.0), vec![NoteEvent::Off { key: 60 }]);
        // [1.0,1.5): on of 62, and its off ends exactly at 1.5 = t1, excluded
        assert_eq!(events_in_block(&notes, 1.0, 1.5).len(), 1);
        assert!(matches!(events_in_block(&notes, 1.0, 2.0)[1], NoteEvent::Off { key: 62 }));
    }

    fn sine(freq: f64, amp: f32, frames: usize, rate: i32) -> Vec<f32> {
        (0..frames)
            .map(|i| (amp as f64 * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    #[test]
    fn silent_stats_are_the_floor_values() {
        let z = vec![0.0f32; 4800];
        let s = analyse(&z, &z, 48000);
        assert_eq!(s.peak, 0.0);
        assert!((s.peak_db - -180.0).abs() < 1e-3); // 20*log10(f32 1e-9)
        assert!((s.rms_db - -180.0).abs() < 1e-3);
        assert_eq!((s.last, s.width, s.centroid_hz, s.body_hz), (0, 0.0, 0.0, 0.0));
        assert!(s.problem);
    }

    #[test]
    fn sine_stats_centroid_and_body_pitch() {
        let rate = 48000;
        let x = sine(440.0, 0.5, rate as usize, rate);
        let s = analyse(&x, &x, rate);
        assert!((s.peak - 0.5).abs() < 0.001);
        assert!((s.peak_db - (20.0 * 0.5f64.log10())).abs() < 0.05);
        assert!((s.rms_db - (10.0 * 0.125f64.log10())).abs() < 0.1); // mean square of a 0.5 sine = 0.125
        assert!(!s.problem);
        assert_eq!(s.width, 0.0); // l == r: no side energy
        assert!((s.body_hz - 440.0).abs() < 12.0, "body {}", s.body_hz);
        assert!((s.centroid_hz - 440.0).abs() < 30.0, "centroid {}", s.centroid_hz);
        let hi = sine(2000.0, 0.5, rate as usize, rate);
        assert!(centroid(&hi, rate) > s.centroid_hz + 500.0);
    }

    #[test]
    fn width_and_nan_and_last_frame() {
        let mut l = vec![0.0f32; 4800];
        let r = vec![0.0f32; 4800];
        l[100] = 1.0;
        let s = analyse(&l, &r, 48000);
        assert_eq!(s.last, 100);
        // constant centre-minus-side: l=1,r=0 for a second gives width 1
        let ones = vec![1.0f32; 4800];
        let zeros = vec![0.0f32; 4800];
        assert!((analyse(&ones, &zeros, 48000).width - 1.0).abs() < 1e-12);
        assert_eq!(wav_trimmed_len(48000, 100, 48000), 100 + 4800);
        assert_eq!(wav_trimmed_len(2000, 1999, 48000), 2000);
        let mut bad = vec![0.0f32; 100];
        bad[3] = f32::NAN;
        assert!(analyse(&bad, &bad, 48000).problem);
    }

    #[test]
    fn report_and_cannot_build_formatting() {
        assert_eq!(
            cannot_build_line("Deep Kick"),
            format!("{:<28}  (cannot build)\n", "Deep Kick")
        );
        let z = vec![0.0f32; 480];
        let s = analyse(&z, &z, 48000);
        let line = report_line("kicks", "Silent", &s, 48000);
        assert!(line.starts_with("kicks        Silent"), "{line}");
        assert!(line.contains("peak -180.0  rms -180.0"), "{line}");
        assert!(line.ends_with("  <-- CHECK\n"), "{line}");
    }

    #[test]
    fn wav16_bytes_and_name() {
        let w = write_wav16(&[0.5, 2.0], &[-2.0, 0.0], 48000);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(&w[12..16], b"fmt ");
        assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 48000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 8);
        // lround(clamp(x) * 32767): 0.5 -> 16384 (half away from zero), clamped rails at +-32767
        assert_eq!(i16::from_le_bytes(w[44..46].try_into().unwrap()), 16384);
        assert_eq!(i16::from_le_bytes(w[46..48].try_into().unwrap()), -32767);
        assert_eq!(i16::from_le_bytes(w[48..50].try_into().unwrap()), 32767);
        assert_eq!(wav_file_name("fruit-kick", "Deep Kick!"), "fruit-kick-Deep_Kick_.wav");
    }
}

// LYNX vocal lab: runs LYNX Tune (core/LynxTune.h, the real-time pitch corrector) offline on a WAV, in
// blocks, for the scoring in tools/vocallab/tunelab.py. The output is latency-compensated (the same length as the
// input, sample-aligned with it) so it can be compared with the source and the ideals directly.
//
// usage: lynxtunelab <in.wav> <out.wav|-> [name=value ...]
//   retune=<ms>  humanize=<%>  flex=<%>  scale=<0..13 (0 chromatic)>  key=<0..11>  formant=<0|1>  fshift=<st>
//   natvib=<dB>  range=<0..3>  low=<0|1>  tracking=<0..1>  mix=<0..1>  block=<samples, 256>  rev=<the hidden revision>
//   ignorevib=<0|1>  p<index>=<raw 0..1 value>  (any parameter by index)
//   trace=<path.csv>   per-block meters: time, sung note, target note, applied correction (semitones)
//   bench=<N>          process the file N more times and print the timing (ns per sample; the C++
//                      tool's perf-event instruction count is not available in this port and reads −1)
//
// Port of tools/lynxtunelab.cpp. Exit codes: 1 usage / unknown option, 2 cannot read the input WAV.

use std::io::Write;
use std::time::Instant;

use lynx_tools_d::lynx_tune as lt;

/// C `atoi`: `(int)strtol` - the numeric prefix, saturating at LONG_MIN/LONG_MAX, the
/// cast to int wrapping modulo 2^32 (0 when there is no number).
fn atoi(s: &str) -> i32 {
    let b = s.trim_start().as_bytes();
    let (neg, rest) = match b.first() {
        Some(b'-') => (true, &b[1..]),
        Some(b'+') => (false, &b[1..]),
        _ => (false, b),
    };
    let mut mag: u64 = 0;
    let mut any = false;
    let mut overflow = false;
    for &c in rest {
        if c.is_ascii_digit() {
            any = true;
            match mag.checked_mul(10).and_then(|m| m.checked_add((c - b'0') as u64)) {
                Some(m) => mag = m,
                None => overflow = true,
            }
        } else {
            break;
        }
    }
    if !any {
        return 0;
    }
    let limit: u64 = if neg { 1 << 63 } else { i64::MAX as u64 };
    if overflow || mag > limit {
        return if neg { 0 } else { -1 };
    }
    if neg {
        (mag as i64).wrapping_neg() as i32
    } else {
        mag as i32
    }
}

/// C `atof`: strtod's longest valid prefix (0 when there is none).
fn atof(s: &str) -> f64 {
    let s = s.trim_start();
    for end in (1..=s.len()).rev() {
        if let Ok(v) = s[..end].parse::<f64>() {
            return v;
        }
    }
    0.0
}

struct Wav {
    sr: f64,
    x: Vec<f32>, // mono (a stereo file is mixed down)
}

fn u16_at(d: &[u8], at: usize) -> u32 {
    d.get(at).copied().unwrap_or(0) as u32 | (d.get(at + 1).copied().unwrap_or(0) as u32) << 8
}
fn u32_at(d: &[u8], at: usize) -> u32 {
    u16_at(d, at) | u16_at(d, at + 2) << 16
}

fn read_wav(path: &str) -> Option<Wav> {
    let d = std::fs::read(path).ok()?;
    if d.len() < 12 || &d[0..4] != b"RIFF" {
        return None;
    }
    let (mut fmt, mut ch, mut bits) = (0u32, 0u32, 0u32);
    let mut sr = 48000.0f64;
    let mut i = 12usize;
    while i + 8 <= d.len() {
        let n = u32_at(&d, i + 4) as usize;
        if &d[i..i + 4] == b"fmt " {
            fmt = u16_at(&d, i + 8);
            ch = u16_at(&d, i + 10);
            sr = u32_at(&d, i + 12) as f64;
            bits = u16_at(&d, i + 22);
            if fmt == 0xFFFE && n >= 26 {
                fmt = u16_at(&d, i + 32);
            }
        } else if &d[i..i + 4] == b"data" && ch > 0 {
            let bytes = (bits / 8) as usize;
            if bytes == 0 {
                return None;
            }
            let frames = n.min(d.len() - i - 8) / (bytes * ch as usize);
            let mut x = vec![0.0f32; frames];
            for f in 0..frames {
                for c in 0..ch as usize {
                    let p = i + 8 + (f * ch as usize + c) * bytes;
                    let mut v = 0.0f32;
                    if fmt == 3 && bits == 32 {
                        v = f32::from_le_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]);
                    } else if bits == 16 {
                        v = i16::from_le_bytes([d[p], d[p + 1]]) as f32 / 32768.0;
                    } else if bits == 24 {
                        let s = ((d[p] as i32) << 8 | (d[p + 1] as i32) << 16 | (d[p + 2] as i32) << 24) >> 8;
                        v = s as f32 / 8388608.0;
                    }
                    x[f] += v / ch as f32;
                }
            }
            return Some(Wav { sr, x });
        }
        i += 8 + n + (n & 1);
    }
    None
}

fn write_wav(path: &str, x: &[f32], sr: f64) -> bool {
    let Ok(mut f) = std::fs::File::create(path) else {
        return false;
    };
    let data = (x.len() * 4) as u32;
    let mut out: Vec<u8> = Vec::with_capacity(44 + x.len() * 4);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sr as u32).to_le_bytes());
    out.extend_from_slice(&((sr as u32) * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in x {
        out.extend_from_slice(&v.to_le_bytes());
    }
    f.write_all(&out).is_ok()
}

fn main() {
    let a: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    if a.len() < 2 {
        eprintln!("usage: lynxtunelab in.wav out.wav|- [retune=ms humanize=% flex=% scale=N key=N ...]");
        std::process::exit(1);
    }
    let Some(src) = read_wav(&a[0]) else {
        eprintln!("cannot read {}", a[0]);
        std::process::exit(2);
    };
    let mut p = [0.0f32; lt::MAX_EFFECT_PARAMS];
    let defaults = lt::default_params();
    p[..lt::PARAM_COUNT].copy_from_slice(&defaults);
    p[lt::SCALE] = 0.0; // chromatic unless asked
    let mut block: i32 = 256;
    let mut bench: i32 = 0;
    let mut trace = String::new();
    for s in &a[2..] {
        let Some(eq) = s.find('=') else { continue };
        let (key, val) = (&s[..eq], &s[eq + 1..]);
        let v = atof(val);
        match key {
            "retune" => p[lt::RETUNE] = (v.clamp(0.0, 400.0) / 400.0).sqrt() as f32,
            "humanize" => p[lt::HUMANIZE] = (v / 100.0) as f32,
            "flex" => p[lt::FLEX_TUNE] = (v / 100.0) as f32,
            // vocal::scaleCount = 14
            "scale" => p[lt::SCALE] = (v / 13.0) as f32,
            "key" => p[lt::KEY] = (v / 11.0) as f32,
            "formant" => p[lt::FORMANT_PRESERVE] = v as f32,
            "fshift" => p[lt::FORMANT_SHIFT] = (v / 14.0 + 0.5) as f32,
            "natvib" => p[lt::NATURAL_VIBRATO] = (v / 24.0 + 0.5) as f32,
            "range" => p[lt::RANGE] = (v / (lt::RANGE_COUNT as f64 - 1.0)) as f32,
            "low" => p[lt::LOW_LATENCY] = v as f32,
            "tracking" => p[lt::TRACKING] = v as f32,
            "mix" => p[lt::MIX] = v as f32,
            "ignorevib" => p[lt::IGNORE_VIBRATO] = v as f32,
            "rev" => p[lt::PARAM_COUNT] = v as f32, // the hidden revision, right after the named ones
            "block" => block = (v as i32).max(1),
            "bench" => bench = v as i32,
            "trace" => trace = val.to_string(),
            _ if key.len() > 1 && key.starts_with('p') => {
                let idx = atoi(&key[1..]).clamp(0, lt::MAX_EFFECT_PARAMS as i32 - 1) as usize;
                p[idx] = v as f32;
            }
            _ => {
                eprintln!("unknown option {s}");
                std::process::exit(1);
            }
        }
    }

    let mut fx = lt::Engine::make(Some(&p));
    fx.prepare(src.sr);
    let lat = fx.latency_samples();
    let n = src.x.len() as i32;
    let block = block as usize;
    let mut buf = vec![0.0f32; src.x.len() + lat.max(0) as usize + block];
    buf[..src.x.len()].copy_from_slice(&src.x);
    let mut tr = if trace.is_empty() {
        None
    } else {
        std::fs::File::create(&trace).ok()
    };
    if let Some(f) = tr.as_mut() {
        let _ = write!(f, "t,sung,target,shift\n");
    }
    let run_once = |fx: &mut lt::Engine, b: &mut [f32], traced: bool, tr: &mut Option<std::fs::File>| {
        fx.reset();
        let mut i = 0usize;
        while i + block <= b.len() {
            fx.process(&mut b[i..i + block], None, &p);
            if traced {
                if let Some(f) = tr.as_mut() {
                    let _ = write!(
                        f,
                        "{:.5},{:.4},{:.4},{:.5}\n",
                        ((i + block) as i64 - lat as i64) as f64 / src.sr,
                        127.0 * fx.control_output(0),
                        127.0 * fx.control_output(1),
                        4.0 * (fx.control_output(2) - 0.5)
                    );
                }
            }
            i += block;
        }
    };
    run_once(&mut fx, &mut buf, true, &mut tr);
    drop(tr);
    let lat_us = lat.max(0) as usize;
    let out: Vec<f32> = buf[lat_us..lat_us + src.x.len()].to_vec();
    if a[1] != "-" {
        write_wav(&a[1], &out, src.sr);
    }

    let mut ns_per_sample = 0.0f64;
    if bench > 0 {
        let t0 = Instant::now();
        let mut b2_len = 0usize;
        for _ in 0..bench {
            let mut b2 = vec![0.0f32; src.x.len() + lat_us + block];
            b2[..src.x.len()].copy_from_slice(&src.x);
            b2_len = b2.len();
            run_once(&mut fx, &mut b2, false, &mut None);
        }
        let ns = t0.elapsed().as_nanos() as f64;
        ns_per_sample = ns / (bench as f64 * b2_len as f64);
    }
    println!(
        "{{\"latency\": {lat}, \"samples\": {n}, \"ns_per_sample\": {ns_per_sample:.3}, \"instructions_per_sample\": {:.2}}}",
        -1.0f64
    );
}

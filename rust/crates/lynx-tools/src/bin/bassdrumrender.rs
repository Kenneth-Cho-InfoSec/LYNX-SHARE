// Renders a BassDrum state with LYNX's engine exactly like the round-43 reference model drives it (verification
// harness, REA_rodada43 §2.10): bassdrumrender <state.bin> <out.f32> <length> <rate> <BassDrum folder> [blk=N] [nonoise]
//   [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]. Writes interleaved stereo float32.
//
// Port of tools/bassdrumrender.cpp, on lynx-dsp-f's bass_drum::render_reference (the port of
// bassdrum::renderReference). The C++ engine reads `sounddata` and `Noise Samples/` from the folder itself
// (readWave in BassDrum.cpp); the Rust engine takes samples as inputs, so this tool reads those WAVs
// with the same laws.

use std::io::Write;

use lynx_dsp_f::bass_drum::{parse, render_reference, RefNote};

/// C's atoi: optional sign, leading digits, 0 when there are none.
fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        sign = if b[i] == b'-' { -1 } else { 1 };
        i += 1;
    }
    let mut v = 0i64;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    (sign * v) as i32
}

fn atof(s: &str) -> f64 {
    s.trim().parse().unwrap_or(0.0)
}

fn join_path(dir: &str, name: &str) -> String {
    // BassDrum.cpp's joinPath
    let mut dir = dir.to_string();
    if !dir.is_empty() && !dir.ends_with('/') && !dir.ends_with('\\') {
        dir.push(if dir.contains('\\') && !dir.contains('/') { '\\' } else { '/' });
    }
    dir + name
}

/// BassDrum.cpp's readWave: channel 0 of a WAV (PCM 8/16/24/32 or float 32), chunk walk from offset 12,
/// no RIFF check. None when the file is missing or has no usable data chunk.
fn read_wave(path: &str) -> Option<Vec<f32>> {
    let b = std::fs::read(path).ok()?;
    let u32le = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let (mut tag, mut ch, mut bits) = (0u16, 0u16, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut i = 12usize;
    while b.len() >= 8 && i + 8 <= b.len() {
        let n = u32le(i + 4) as usize;
        if &b[i..i + 4] == b"fmt " && i + 24 <= b.len() {
            tag = u16::from_le_bytes([b[i + 8], b[i + 9]]);
            ch = u16::from_le_bytes([b[i + 10], b[i + 11]]);
            bits = u16::from_le_bytes([b[i + 22], b[i + 23]]);
        }
        if &b[i..i + 4] == b"data" {
            let end = (i + 8 + n).min(b.len());
            data = Some(&b[i + 8..end]);
        }
        i += 8 + n + (n & 1);
    }
    let d = data?;
    if ch < 1 || !matches!(bits, 8 | 16 | 24 | 32) {
        return None;
    }
    let frame = ch as usize * bits as usize / 8;
    let n = d.len() / frame;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let p = &d[k * frame..];
        let v = if tag == 3 && bits == 32 {
            f32::from_le_bytes([p[0], p[1], p[2], p[3]])
        } else if bits == 16 {
            i16::from_le_bytes([p[0], p[1]]) as f32 * 3.05175781e-05
        } else if bits == 8 {
            let x = p[0] as f32 * 0.00392156886;
            ((x - 0.5) + x) - 0.5
        } else if bits == 24 {
            let u = ((p[0] as u32) << 8 | (p[1] as u32) << 16 | (p[2] as u32) << 24) >> 8
                | if p[2] & 0x80 != 0 { 0xff00_0000u32 } else { 0 };
            u as i32 as f32 * 1.1920929e-07
        } else {
            i32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f32 * 4.65661287e-10
        };
        out.push(v);
    }
    Some(out)
}

fn read_wave_any_separator(path: &str) -> Option<Vec<f32>> {
    read_wave(path).or_else(|| {
        let p = path.replace('\\', "/");
        if p == path { None } else { read_wave(&p) }
    })
}

fn parse_note(s: &str) -> Option<RefNote> {
    // sscanf("%d,%d,%lf,%lf,%lf,%lf,%d") >= 6: the first six fields must parse, release defaults to -1 (held)
    let f: Vec<&str> = s.split(',').collect();
    if f.len() < 6 {
        return None;
    }
    let mut n = RefNote::default();
    n.start = f[0].trim().parse().ok()?;
    n.key = f[1].trim().parse().ok()?;
    n.init_vol = f[2].trim().parse().ok()?;
    n.final_vol = f[3].trim().parse().ok()?;
    n.final_pan = f[4].trim().parse().ok()?;
    n.pitch_cents = f[5].trim().parse().ok()?;
    if let Some(r) = f.get(6) {
        if let Ok(release) = r.trim().parse() {
            n.release = release;
        }
    }
    Some(n)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 5 {
        eprintln!("usage: bassdrumrender state.bin out.f32 length rate folder [blk=N] [nonoise] [note=s,k,iv,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&args[0]).unwrap_or_default();
    let length = atoi(&args[2]);
    let rate = atof(&args[3]);
    let folder = &args[4];
    let mut blk = 512i32;
    let mut noise = true;
    let mut notes: Vec<RefNote> = Vec::new();
    for a in &args[5..] {
        if let Some(v) = a.strip_prefix("blk=") {
            blk = atoi(v);
        } else if a == "nonoise" {
            noise = false;
        } else if let Some(v) = a.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    let table = read_wave_any_separator(&join_path(folder, "sounddata")).unwrap_or_default();
    let noise_name = parse(&state).map(|p| p.noise).unwrap_or_default();
    let noise_sample = if noise && !noise_name.is_empty() {
        read_wave_any_separator(&join_path(&join_path(folder, "Noise Samples"), &noise_name))
    } else {
        None
    };
    let out = render_reference(
        &state,
        &notes,
        rate,
        length.max(0) as usize,
        &table,
        noise_sample.as_deref(),
        blk.max(1) as usize,
        noise,
    );
    if out.is_empty() {
        eprintln!("state or table not usable");
        std::process::exit(1);
    }
    let Ok(mut f) = std::fs::File::create(&args[1]) else {
        std::process::exit(1);
    };
    let mut buf = Vec::with_capacity(out.len() * 4);
    for v in &out {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    if f.write_all(&buf).is_err() {
        std::process::exit(1);
    }
}

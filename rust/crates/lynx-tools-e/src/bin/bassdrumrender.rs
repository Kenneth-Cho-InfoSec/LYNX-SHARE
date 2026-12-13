// bassdrumrender: renders a BassDrum state with LYNX's engine exactly like the round-43 reference model drives it.
// Usage: bassdrumrender <state.bin> <out.f32> <length> <rate> <BassDrum folder> [blk=N] [nonoise]
//                       [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]
// Writes interleaved stereo float32.
//
// Port of tools/bassdrumrender.cpp. The folder holds `sounddata` and `Noise Samples/` as in an FL installation;
// the C++ engine reads them itself, the Rust engine takes them as samples, so this tool reads the WAVs.

use std::io::Write;

use lynx_dsp_f::bass_drum::{RefNote, parse, render_reference};
use lynx_tools_e::bench::{atof, atoi};

fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir.ends_with('/') || dir.ends_with('\\') {
        return format!("{dir}{name}");
    }
    let sep = if dir.contains('\\') && !dir.contains('/') { '\\' } else { '/' };
    format!("{dir}{sep}{name}")
}

/// The first channel of a WAV (PCM 8/16/24/32 or 32-bit float), as `BassDrum.cpp`'s readWave does.
fn read_wave(path: &str) -> Option<Vec<f32>> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut tag, mut ch, mut bits) = (0u16, 0u16, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut i = 12usize;
    while i + 8 <= b.len() {
        let size = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let body = &b[i + 8..(i + 8 + size).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " if body.len() >= 16 => {
                tag = u16::from_le_bytes([body[0], body[1]]);
                ch = u16::from_le_bytes([body[2], body[3]]);
                bits = u16::from_le_bytes([body[14], body[15]]);
            }
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + size + (size & 1);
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
        let v = match (tag, bits) {
            (3, 32) => f32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            (_, 16) => i16::from_le_bytes([p[0], p[1]]) as f32 * 3.05175781e-05,
            (_, 8) => {
                let x = p[0] as f32 * 0.00392156886;
                ((x - 0.5) + x) - 0.5
            }
            (_, 24) => {
                let raw = i32::from_le_bytes([0, p[0], p[1], p[2]]) >> 8;
                raw as f32 * 1.1920929e-07
            }
            (_, 32) => u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f32 * 4.65661287e-10,
            _ => 0.0,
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
        n.release = r.trim().parse().ok()?;
    }
    Some(n)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 5 {
        eprintln!("usage: bassdrumrender state.bin out.f32 length rate folder [blk=N] [nonoise] [note=s,k,iv,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length = atoi(&a[2]);
    let rate = atof(&a[3]);
    let folder = &a[4];
    let mut blk = 512usize;
    let mut noise = true;
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[5..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            blk = atoi(v).max(1) as usize;
        } else if arg == "nonoise" {
            noise = false;
        } else if let Some(v) = arg.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    if length <= 0 {
        eprintln!("state or table not usable");
        std::process::exit(1);
    }
    let Some(table) = read_wave_any_separator(&join_path(folder, "sounddata")) else {
        eprintln!("state or table not usable");
        std::process::exit(1);
    };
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
        length as usize,
        &table,
        noise_sample.as_deref(),
        blk,
        noise,
    );
    if out.is_empty() {
        eprintln!("state or table not usable");
        std::process::exit(1);
    }
    let Ok(mut f) = std::fs::File::create(&a[1]) else { std::process::exit(1) };
    let mut bytes = Vec::with_capacity(out.len() * 4);
    for v in out {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    if f.write_all(&bytes).is_err() {
        std::process::exit(1);
    }
}

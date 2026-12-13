// morphinerender: renders a Morphine state with LYNX's engine exactly like the round-39 reference model drives it.
// Usage: morphinerender <state.bin> <out.f32> <length> <rate> <noise.wav|-> [blk=N] [bpm=X] [ratechange]
//                       [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]
// Writes interleaved stereo float32.
//
// Port of tools/morphinerender.cpp.

use std::io::Write;

use lynx_dsp_b::morphine::{RefNote, render_reference};
use lynx_tools_e::bench::{atof, atoi};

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
        eprintln!("usage: morphinerender state.bin out.f32 length rate noise.wav|- [blk=N] [bpm=X] [ratechange] [note=s,k,iv,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length = atoi(&a[2]);
    let rate = atof(&a[3]);
    let noise = if a[4] == "-" { String::new() } else { a[4].clone() };
    let mut blk = 512;
    let mut bpm = 120.0;
    let mut rate_change = false;
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[5..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            blk = atoi(v);
        } else if let Some(v) = arg.strip_prefix("bpm=") {
            bpm = atof(v);
        } else if arg == "ratechange" {
            rate_change = true;
        } else if let Some(v) = arg.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    let out = render_reference(&state, &notes, rate, length, &noise, blk, bpm, rate_change);
    if out.is_empty() {
        eprintln!("state not usable");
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

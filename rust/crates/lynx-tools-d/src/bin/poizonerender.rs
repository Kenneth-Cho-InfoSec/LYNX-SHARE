// poizonerender: renders a PoiZone state with LYNX's engine exactly like the round-44 reference model
// drives it. poizonerender <state.bin> <out.f32> <length> <rate> [blk=N] [bpm=X] [maxpoly=N] [panlaw]
//   [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]. Writes interleaved stereo float32.
//
// Port of tools/poizonerender.cpp.

use lynx_dsp_b::poi_zone::{RefNote, render_reference};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 4 {
        eprintln!(
            "usage: poizonerender state.bin out.f32 length rate [blk=N] [bpm=X] [maxpoly=N] [panlaw] [note=s,k,iv,fv,fp,pc,off ...]"
        );
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length: i32 = a[2].parse().unwrap_or(0);
    let rate: f64 = a[3].parse().unwrap_or(0.0);
    let mut blk = 512;
    let mut max_poly = 0;
    let mut bpm = 120.0;
    let mut pan_law = false;
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[4..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            blk = v.parse().unwrap_or(0);
        } else if let Some(v) = arg.strip_prefix("bpm=") {
            bpm = v.parse().unwrap_or(0.0);
        } else if let Some(v) = arg.strip_prefix("maxpoly=") {
            max_poly = v.parse().unwrap_or(0);
        } else if arg == "panlaw" {
            pan_law = true;
        } else if let Some(v) = arg.strip_prefix("note=") {
            let f: Vec<&str> = v.split(',').collect();
            if f.len() >= 6 {
                let mut n = RefNote::default();
                n.start = f[0].parse().unwrap_or(0);
                n.key = f[1].parse().unwrap_or(0);
                n.init_vol = f[2].parse().unwrap_or(0.0);
                n.final_vol = f[3].parse().unwrap_or(0.0);
                n.final_pan = f[4].parse().unwrap_or(0.0);
                n.pitch_cents = f[5].parse().unwrap_or(0.0);
                n.release = if f.len() > 6 { f[6].parse().unwrap_or(-1) } else { -1 };
                notes.push(n);
            }
        }
    }
    let out = render_reference(&state, &notes, rate, length, blk, bpm, max_poly, pan_law);
    if out.is_empty() {
        eprintln!("state not usable");
        std::process::exit(1);
    }
    let mut raw = Vec::with_capacity(out.len() * 4);
    for s in &out {
        raw.extend_from_slice(&s.to_le_bytes());
    }
    if std::fs::write(&a[1], raw).is_err() {
        std::process::exit(1);
    }
}

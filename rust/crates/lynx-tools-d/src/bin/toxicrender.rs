// Renders a Toxic Biohazard state with LYNX's engine exactly like our round-45 reference model drives it (verification
// harness, REA_rodada45 §5): toxicrender <state.bin> <out.f32> <length> <rate> <dllPath> [blk=N] [bpm=X] [maxpoly=N]
//   [nofx] [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]. Writes interleaved stereo float32.
//
// Port of tools/toxicrender.cpp.

use lynx_dsp_b::toxic::{RefNote, render_reference};

/// C `atoi`/`atof`: numeric prefix of the string (0 when there is none).
fn atoi(s: &str) -> i32 {
    let v = conv_i64(s).unwrap_or(0);
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn atof(s: &str) -> f64 {
    conv_f64(s).unwrap_or(0.0)
}

fn conv_i64(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let b = t.as_bytes();
    let start = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let mut end = start;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        None
    } else {
        t[..end].parse().ok()
    }
}

fn conv_f64(s: &str) -> Option<f64> {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let mut digit = false;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
        digit = true;
    }
    if end < b.len() && b[end] == b'.' {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
            digit = true;
        }
    }
    if !digit {
        return None;
    }
    if end < b.len() && (b[end] == b'e' || b[end] == b'E') {
        let mut e = end + 1;
        if e < b.len() && matches!(b[e], b'-' | b'+') {
            e += 1;
        }
        let ds = e;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > ds {
            end = e;
        }
    }
    t[..end].parse().ok()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 5 {
        eprintln!("usage: toxicrender state.bin out.f32 length rate dllPath [blk=N] [bpm=X] [maxpoly=N] [nofx] [note=s,k,iv,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length = atoi(&a[2]);
    let rate = atof(&a[3]);
    let dll = &a[4];
    let mut blk = 512;
    let mut bpm = 125.0;
    let mut max_poly = 0;
    let mut fx = true;
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[5..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            blk = atoi(v);
        } else if let Some(v) = arg.strip_prefix("bpm=") {
            bpm = atof(v);
        } else if let Some(v) = arg.strip_prefix("maxpoly=") {
            max_poly = atoi(v);
        } else if arg == "nofx" {
            fx = false;
        } else if let Some(v) = arg.strip_prefix("note=") {
            let f: Vec<&str> = v.split(',').collect();
            if f.len() >= 6 {
                let c: Vec<Option<i64>> = f.iter().map(|x| conv_i64(x)).collect();
                let d: Vec<Option<f64>> = f.iter().map(|x| conv_f64(x)).collect();
                // sscanf "%d,%d,%lf,%lf,%lf,%lf,%d" needs the first six conversions
                if c[0].is_some() && c[1].is_some() && d[2].is_some() && d[3].is_some() && d[4].is_some() && d[5].is_some() {
                    notes.push(RefNote {
                        start: c[0].unwrap() as i32,
                        key: c[1].unwrap() as i32,
                        init_vol: d[2].unwrap(),
                        final_vol: d[3].unwrap(),
                        final_pan: d[4].unwrap(),
                        pitch_cents: d[5].unwrap(),
                        release: if f.len() > 6 { c[6].unwrap_or(-1) as i32 } else { -1 },
                    });
                }
            }
        }
    }
    let out = render_reference(&state, &notes, rate, length, dll, blk, bpm, max_poly, fx);
    if out.is_empty() {
        eprintln!("state not usable (or its waves need the DLL)");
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

// dx10render: renders a Fruity DX10 state with LYNX's engine exactly like the round-42
// reference model drives it. dx10render <state.bin> <out.f32> <length> <rate> [blk=N]
//   [maxpoly=N] [tick=N] [ppq=N] [tempo=X] [note=s,k,iv,fv,fp,po,off ...]. Writes
// interleaved stereo float32.
//
// Port of tools/dx10render.cpp.

use lynx_tools_d::dx10::{RefNote, RefOptions, render_reference};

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
    if neg { (mag as i64).wrapping_neg() as i32 } else { mag as i32 }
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

/// The C++ tool's `sscanf("%d,%d,%lf,%lf,%lf,%lf,%d", ...)`: the note counts when
/// the first six conversions match; the release is the seventh when it matches.
fn parse_note(v: &str) -> Option<RefNote> {
    let f: Vec<&str> = v.split(',').collect();
    if f.len() < 6 {
        return None;
    }
    let mut n = RefNote {
        start: atoi(f[0]),
        key: atoi(f[1]),
        init_vol: atof(f[2]),
        final_vol: atof(f[3]),
        final_pan: atof(f[4]),
        pitch_offset: atof(f[5]),
        release: -1,
    };
    if let Some(r) = f.get(6) {
        n.release = atoi(r);
    }
    Some(n)
}

fn main() {
    let a: Vec<String> = std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()).collect();
    if a.len() < 4 {
        eprintln!(
            "usage: dx10render state.bin out.f32 length rate [blk=N] [maxpoly=N] [tick=N] [ppq=N] [tempo=X] [note=s,k,iv,fv,fp,po,off ...]"
        );
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length = atoi(&a[2]);
    let rate = atof(&a[3]);
    let mut opt = RefOptions::default();
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[4..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            opt.block = atoi(v);
        } else if let Some(v) = arg.strip_prefix("maxpoly=") {
            opt.max_poly = atoi(v);
        } else if let Some(v) = arg.strip_prefix("tick=") {
            opt.tick = atoi(v);
        } else if let Some(v) = arg.strip_prefix("ppq=") {
            opt.ppq = atoi(v);
        } else if let Some(v) = arg.strip_prefix("tempo=") {
            opt.tempo = atof(v);
        } else if let Some(v) = arg.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    let out = render_reference(&state, &notes, rate, length, &opt);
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

// Renders a Drumaxx state with LYNX's engine like the round-67 EXEC harness drives the DLL (verification harness,
// REA_rodada67 §9): drumaxxrender <state.bin> <out.f32> <length> <rate> [blk=N] [note=start,key,initVol,finalVol,cents ...]
//
// Port of tools/drumaxxrender.cpp, on lynx-dsp-f's drumaxx::render_reference.

use std::io::Write;

use lynx_dsp_f::drumaxx::{RefNote, render_reference};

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

fn parse_note(s: &str) -> Option<RefNote> {
    let f: Vec<&str> = s.split(',').collect();
    if f.len() < 5 {
        return None;
    }
    Some(RefNote {
        start: f[0].trim().parse().ok()?,
        key: f[1].trim().parse().ok()?,
        init_vol: f[2].trim().parse().ok()?,
        final_vol: f[3].trim().parse().ok()?,
        pitch_offset: f[4].trim().parse().ok()?,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("usage: drumaxxrender state.bin out.f32 length rate [blk=N] [note=s,k,iv,fv,cents ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&args[0]).unwrap_or_default();
    let length = atoi(&args[2]);
    let rate = atof(&args[3]);
    let mut blk = 512i32;
    let mut notes: Vec<RefNote> = Vec::new();
    for a in &args[4..] {
        if let Some(v) = a.strip_prefix("blk=") {
            blk = atoi(v);
        } else if let Some(v) = a.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    let out = render_reference(
        &state,
        &notes,
        rate,
        length.max(0) as usize,
        blk.max(1) as usize,
    );
    if out.is_empty() {
        eprintln!("state not usable");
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

// Renders a Fruit Kick state with LYNX's engine exactly like the round-43 reference model drives it (verification
// harness, REA_rodada43 §1.9): fruitkickrender <state.bin> <out.f32> <length> <rate> [blk=N] [tick=first,period]
//   [tempo=X] [render] [note=start,key,finalVol,finalPan,pitchCents,release ...]. Writes interleaved stereo float32;
//   `render` = as while LYNX exports (FL's file-render waveshaper routine, REA_rodada55 §2.3).
//
// Port of tools/fruitkickrender.cpp, on lynx-dsp-f's fruit_kick::render_reference (the port of
// fruitkick::renderReference; ppq 96 is the C++ default and `render` maps to its offline flag).

use std::io::Write;

use lynx_dsp_f::fruit_kick::{RefNote, render_reference};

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
    // sscanf("%d,%d,%lf,%lf,%lf,%d") >= 5: the first five fields must parse, release defaults to -1 (held)
    let f: Vec<&str> = s.split(',').collect();
    if f.len() < 5 {
        return None;
    }
    let mut n = RefNote::default();
    n.start = f[0].trim().parse::<i64>().ok()? as usize;
    n.key = f[1].trim().parse().ok()?;
    n.final_vol = f[2].trim().parse().ok()?;
    n.final_pan = f[3].trim().parse().ok()?;
    n.pitch_cents = f[4].trim().parse().ok()?;
    if let Some(r) = f.get(5) {
        if let Ok(release) = r.trim().parse() {
            n.release = release;
        }
    }
    Some(n)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("usage: fruitkickrender state.bin out.f32 length rate [blk=N] [tick=first,period] [tempo=X] [note=s,k,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&args[0]).unwrap_or_default();
    let length = atoi(&args[2]);
    let rate = atof(&args[3]);
    let mut blk = 512i32;
    let mut tempo = 140.0;
    let mut offline = false;
    let mut ticks: Vec<usize> = Vec::new();
    let mut notes: Vec<RefNote> = Vec::new();
    for a in &args[4..] {
        if a == "render" {
            offline = true;
        } else if let Some(v) = a.strip_prefix("blk=") {
            blk = atoi(v);
        } else if let Some(v) = a.strip_prefix("tempo=") {
            tempo = atof(v);
        } else if let Some(v) = a.strip_prefix("tick=") {
            let f: Vec<&str> = v.split(',').collect();
            if f.len() >= 2 {
                if let (Ok(first), Ok(period)) = (f[0].trim().parse::<i64>(), f[1].trim().parse::<i64>()) {
                    if period > 0 {
                        let mut t = first;
                        while t < length as i64 {
                            if t >= 0 {
                                ticks.push(t as usize);
                            }
                            t += period;
                        }
                    }
                }
            }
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
        &ticks,
        tempo,
        96,
        offline,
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

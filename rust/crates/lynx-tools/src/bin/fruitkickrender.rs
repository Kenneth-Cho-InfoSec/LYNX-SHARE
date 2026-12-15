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

/// `sscanf` `%d` at `pos`: leading whitespace, optional sign, digits (clamped on overflow).
fn scan_i(s: &str, pos: &mut usize) -> Option<i64> {
    let b = s.as_bytes();
    let mut p = *pos;
    while p < b.len() && b[p].is_ascii_whitespace() {
        p += 1;
    }
    let start = p;
    if p < b.len() && (b[p] == b'-' || b[p] == b'+') {
        p += 1;
    }
    let digits = p;
    while p < b.len() && b[p].is_ascii_digit() {
        p += 1;
    }
    if p == digits {
        return None;
    }
    *pos = p;
    s[start..p].parse::<i64>().ok().or_else(|| Some(if s[start..].starts_with('-') { i64::MIN } else { i64::MAX }))
}

/// `strtod` longest valid prefix at `pos` (decimal, or inf/nan), as sscanf `%lf` reads it.
fn scan_f(s: &str, pos: &mut usize) -> Option<f64> {
    let b = s.as_bytes();
    let mut p = *pos;
    while p < b.len() && b[p].is_ascii_whitespace() {
        p += 1;
    }
    let start = p;
    let rest = s[p..].to_ascii_lowercase();
    let neg = rest.starts_with('-');
    let body = rest.strip_prefix(['-', '+']).unwrap_or(&rest);
    for word in ["infinity", "inf", "nan"] {
        if body.starts_with(word) {
            *pos = p + (rest.len() - body.len()) + word.len();
            return Some(if neg { -1.0 } else { 1.0 } * if word == "nan" { f64::NAN } else { f64::INFINITY });
        }
    }
    if p < b.len() && (b[p] == b'-' || b[p] == b'+') {
        p += 1;
    }
    let mut digit = false;
    while p < b.len() && b[p].is_ascii_digit() {
        p += 1;
        digit = true;
    }
    if p < b.len() && b[p] == b'.' {
        p += 1;
        while p < b.len() && b[p].is_ascii_digit() {
            p += 1;
            digit = true;
        }
    }
    if !digit {
        return None;
    }
    if p < b.len() && (b[p] == b'e' || b[p] == b'E') {
        let mut e = p + 1;
        if e < b.len() && (b[e] == b'-' || b[e] == b'+') {
            e += 1;
        }
        let ds = e;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > ds {
            p = e;
        }
    }
    *pos = p;
    s[start..p].parse::<f64>().ok()
}

fn comma(s: &str, pos: &mut usize) -> bool {
    if s.as_bytes().get(*pos) == Some(&b',') {
        *pos += 1;
        true
    } else {
        false
    }
}

fn atof(s: &str) -> f64 {
    let mut p = 0;
    scan_f(s, &mut p).unwrap_or(0.0)
}

fn parse_note(s: &str) -> Option<RefNote> {
    // sscanf("%d,%d,%lf,%lf,%lf,%d") >= 5: the first five conversions (with their literal
    // commas) must match; the release is the sixth when it matches, else -1 (held)
    let mut p = 0;
    let mut n = RefNote::default();
    n.start = scan_i(s, &mut p)? as usize;
    if !comma(s, &mut p) {
        return None;
    }
    n.key = scan_i(s, &mut p)?.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    if !comma(s, &mut p) {
        return None;
    }
    n.final_vol = scan_f(s, &mut p)?;
    if !comma(s, &mut p) {
        return None;
    }
    n.final_pan = scan_f(s, &mut p)?;
    if !comma(s, &mut p) {
        return None;
    }
    n.pitch_cents = scan_f(s, &mut p)?;
    if comma(s, &mut p) {
        if let Some(release) = scan_i(s, &mut p) {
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
            // sscanf("tick=%d,%d") == 2
            let mut p = 0;
            let scanned = scan_i(v, &mut p).filter(|_| comma(v, &mut p)).map(|first| (first, scan_i(v, &mut p)));
            if let Some((first, Some(period))) = scanned {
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

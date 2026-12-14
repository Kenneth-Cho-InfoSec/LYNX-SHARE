// Renders a GMS state with LYNX's engine exactly like our round-39 reference model drives it (verification
// harness, REA_rodada39 §3.1): gmsrender <state.bin> <out.f32> <length> <rate> <wavesDir> [blk=N] [bpm=X] [maxpoly=N]
//   [songpos=X] [nofx] [note=start,key,initVol,finalVol,finalPan,pitchCents,release ...]. Writes interleaved stereo float32.
//
// Port of tools/gmsrender.cpp.

use lynx_editors::gms::{RefNote, render_reference};

/// C `atoi`/`atof`: numeric prefix of the string (0 when there is none).
fn atoi(s: &str) -> i32 {
    let v = conv_i64(s).unwrap_or(0);
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn atof(s: &str) -> f64 {
    scan_f_at(s, &mut 0).unwrap_or(0.0)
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

/// `sscanf` `%d` at `pos`: skips whitespace, then an optional sign and digits.
fn scan_i_at(s: &str, pos: &mut usize) -> Option<i64> {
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
    s[start..p].parse::<i64>().ok().or_else(|| {
        if s[start..].starts_with('-') { Some(i64::MIN) } else { Some(i64::MAX) }
    })
}

/// `sscanf` `%lf` at `pos`: strtod's longest valid prefix (decimal, or inf/nan).
fn scan_f_at(s: &str, pos: &mut usize) -> Option<f64> {
    let b = s.as_bytes();
    let mut p = *pos;
    while p < b.len() && b[p].is_ascii_whitespace() {
        p += 1;
    }
    let start = p;
    let rest = &s[p..];
    let lower = rest.to_ascii_lowercase();
    let body = lower.strip_prefix('-').or_else(|| lower.strip_prefix('+')).unwrap_or(&lower);
    let sign = if lower.starts_with('-') { -1.0 } else { 1.0 };
    if let Some(word) = ["infinity", "inf", "nan"].iter().find(|w| body.starts_with(**w)) {
        *pos = p + (lower.len() - body.len()) + word.len();
        return Some(sign * if *word == "nan" { f64::NAN } else { f64::INFINITY });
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

fn scan_comma(s: &str, pos: &mut usize) -> bool {
    if s.as_bytes().get(*pos) == Some(&b',') {
        *pos += 1;
        true
    } else {
        false
    }
}

/// The C++ tool's `sscanf("%d,%d,%lf,%lf,%lf,%lf,%d", ...)` note: accepted only
/// when the first six conversions (with their literal commas) all match; the
/// release is the seventh when it matches, else the RefNote default (-1).
fn parse_note(v: &str) -> Option<RefNote> {
    let mut pos = 0;
    let start = scan_i_at(v, &mut pos)?;
    if !scan_comma(v, &mut pos) {
        return None;
    }
    let key = scan_i_at(v, &mut pos)?;
    if !scan_comma(v, &mut pos) {
        return None;
    }
    let init_vol = scan_f_at(v, &mut pos)?;
    if !scan_comma(v, &mut pos) {
        return None;
    }
    let final_vol = scan_f_at(v, &mut pos)?;
    if !scan_comma(v, &mut pos) {
        return None;
    }
    let final_pan = scan_f_at(v, &mut pos)?;
    if !scan_comma(v, &mut pos) {
        return None;
    }
    let pitch_cents = scan_f_at(v, &mut pos)?;
    let mut release = -1i64;
    if scan_comma(v, &mut pos) {
        if let Some(r) = scan_i_at(v, &mut pos) {
            release = r;
        }
    }
    Some(RefNote {
        start: start.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        key: key.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        init_vol,
        final_vol,
        final_pan,
        pitch_cents,
        release: release.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
    })
}


fn main() {
    let a: Vec<String> = std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()).collect();
    if a.len() < 5 {
        eprintln!("usage: gmsrender state.bin out.f32 length rate wavesDir [blk=N] [bpm=X] [maxpoly=N] [songpos=X] [nofx] [note=s,k,iv,fv,fp,pc,off ...]");
        std::process::exit(2);
    }
    let state = std::fs::read(&a[0]).unwrap_or_default();
    let length = atoi(&a[2]);
    let rate = atof(&a[3]);
    let waves = &a[4];
    let mut blk = 512;
    let mut max_poly = 0;
    let mut bpm = 140.0;
    let mut song_pos = -1.0;
    let mut fx = true;
    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[5..] {
        if let Some(v) = arg.strip_prefix("blk=") {
            blk = atoi(v);
        } else if let Some(v) = arg.strip_prefix("bpm=") {
            bpm = atof(v);
        } else if let Some(v) = arg.strip_prefix("maxpoly=") {
            max_poly = atoi(v);
        } else if let Some(v) = arg.strip_prefix("songpos=") {
            song_pos = atof(v);
        } else if arg == "nofx" {
            fx = false;
        } else if let Some(v) = arg.strip_prefix("note=") {
            if let Some(n) = parse_note(v) {
                notes.push(n);
            }
        }
    }
    let out = render_reference(&state, &notes, rate, length, waves, blk, bpm, max_poly, song_pos, fx);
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

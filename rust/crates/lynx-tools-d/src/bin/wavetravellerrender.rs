// Renders FL's Wave Traveller engine (core/WaveTraveller) from an FL state and a sample, for the comparisons
// against the plugin DLL: wavetravellerrender state.bin sample.f32 channels length rate tempo taps frames out.f32
//   [events...]  (on=<frame>,<key>,<finalVol>,<finalPan>,<pitch offset cents>[,<initPan>], off=<frame>,<note index>).
// sample.f32 is planar float32; taps 0 = live mode, 64/128/256 = render mode. Writes interleaved stereo float32.
//
// Port of tools/wavetravellerrender.cpp.

use lynx_engine::time_stretch::SampleData;
use lynx_ui_k::wave_traveller::{
    NoteParams, RefNote, State, parse_state, render_reference, sample_from,
};

/// C `atoi`: numeric prefix of the string (0 when there is none).
fn atoi(s: &str) -> i32 {
    conv_i64(s).unwrap_or(0) as i32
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
        t[..end].parse().ok().or_else(|| {
            // beyond i64: strtol's LONG clamp, as scan_i_at does
            if t.starts_with('-') { Some(i64::MIN) } else { Some(i64::MAX) }
        })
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

/// `sscanf` `%f` at `pos`: strtod's longest valid prefix (decimal, or inf/nan).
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
    // strtod hex float (after the optional sign): 0x<hex>[.<hex>][p<exp>].
    // glibc scanf fails the whole conversion when there is no hex digit
    // after 0x, or a 'p' with no exponent digits.
    {
        let hex_start = if p < b.len() && (b[p] == b'-' || b[p] == b'+') { p + 1 } else { p };
        if hex_start + 1 < b.len() && b[hex_start] == b'0' && (b[hex_start + 1] == b'x' || b[hex_start + 1] == b'X') {
            let mut q = hex_start + 2;
            let mut acc: u128 = 0;
            let mut exp2: i64 = 0;
            let mut any = false;
            // Integer hex digits: past u128 capacity a digit only bumps the exponent.
            while q < b.len() && (b[q] as char).is_ascii_hexdigit() {
                let d = (b[q] as char).to_digit(16).unwrap() as u128;
                if acc <= (u128::MAX - d) / 16 {
                    acc = acc * 16 + d;
                } else {
                    exp2 += 4;
                }
                any = true;
                q += 1;
            }
            if q < b.len() && b[q] == b'.' {
                q += 1;
                while q < b.len() && (b[q] as char).is_ascii_hexdigit() {
                    let d = (b[q] as char).to_digit(16).unwrap() as u128;
                    if acc <= (u128::MAX - d) / 16 {
                        acc = acc * 16 + d;
                        exp2 -= 4;
                    }
                    any = true;
                    q += 1;
                }
            }
            if !any {
                return None;
            }
            if q < b.len() && (b[q] == b'p' || b[q] == b'P') {
                let mut e = q + 1;
                let mut esign: i64 = 1;
                if e < b.len() && (b[e] == b'-' || b[e] == b'+') {
                    if b[e] == b'-' {
                        esign = -1;
                    }
                    e += 1;
                }
                let ds = e;
                let mut ev: i64 = 0;
                while e < b.len() && b[e].is_ascii_digit() {
                    ev = ev.saturating_mul(10).saturating_add((b[e] - b'0') as i64);
                    e += 1;
                }
                if e == ds {
                    return None;
                }
                exp2 += esign * ev;
                q = e;
            }
            *pos = q;
            let mut v = acc as f64;
            while exp2 > 0 {
                let step = exp2.min(512);
                v *= f64::powi(2.0, step as i32);
                exp2 -= step;
                if !v.is_finite() {
                    break;
                }
            }
            while exp2 < 0 {
                let step = exp2.max(-512);
                v *= f64::powi(2.0, step as i32);
                exp2 -= step;
                if v == 0.0 {
                    break;
                }
            }
            return Some(sign * v);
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

fn scan_comma(s: &str, pos: &mut usize) -> bool {
    if s.as_bytes().get(*pos) == Some(&b',') {
        *pos += 1;
        true
    } else {
        false
    }
}


/// C `printf("%.9g")`.
fn format_g9(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    if !v.is_finite() {
        return if v.is_nan() {
            "nan".to_string()
        } else if v < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    const P: i32 = 9;
    // the exponent of the value after rounding to P significant digits
    let exp: i32 = format!("{:.*e}", (P - 1) as usize, v.abs()).split_once('e').unwrap().1.parse().unwrap();
    let trim = |s: &str| -> String {
        let mut s = s.to_string();
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    };
    if exp < -4 || exp >= P {
        let raw = format!("{:.*e}", (P - 1) as usize, v);
        let (mantissa, e) = raw.split_once('e').unwrap();
        let e: i32 = e.parse().unwrap();
        format!("{}e{}{:02}", trim(mantissa), if e < 0 { '-' } else { '+' }, e.abs())
    } else {
        let decimals = (P - 1 - exp).max(0) as usize;
        trim(&format!("{:.*}", decimals, v))
    }
}

fn main() {
    let a: Vec<String> = std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()).collect();
    if a.len() < 9 {
        eprintln!(
            "usage: {} state.bin sample.f32 channels length rate tempo taps frames out.f32 [events]",
            std::env::args_os().next().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "wavetravellerrender".to_string())
        );
        std::process::exit(2);
    }
    let bytes = std::fs::read(&a[0]).unwrap_or_default();
    let mut state = State::default();
    if parse_state(&bytes, &mut state).is_none() {
        eprintln!("state not parsed");
        std::process::exit(1);
    }
    if let Some(dump) = std::env::var_os("WT_DUMP") {
        let index = atoi(&dump.to_string_lossy()).clamp(0, 119) as usize;
        let pt = &state.patches[index];
        println!("N {}", pt.wave_n);
        for i in 0..=pt.wave_n {
            println!("{}", format_g9(pt.wave_table.get(i as usize).copied().unwrap_or(0.0) as f64));
        }
        println!("V {}", pt.vol_n);
        for i in 0..=pt.vol_n {
            println!("{}", format_g9(pt.vol_table.get(i as usize).copied().unwrap_or(0.0) as f64));
        }
        return;
    }
    let chans = atoi(&a[2]);
    let length = atoi(&a[3]);
    let rate = atoi(&a[4]);
    let tempo = atof(&a[5]) as f32;
    let taps = atoi(&a[6]);
    let frames = atoi(&a[7]);

    let count = (chans as i64).saturating_mul(length as i64).max(0) as usize;
    let mut planar = vec![0.0f32; count];
    if let Ok(raw) = std::fs::read(&a[1]) {
        if raw.len() < count * 4 {
            std::process::exit(1);
        }
        for (i, v) in planar.iter_mut().enumerate() {
            *v = f32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap());
        }
    }
    let length = length.max(0) as usize;
    let mut data = SampleData { sample_rate: 44100.0, left: planar[..length.min(count)].to_vec(), ..Default::default() };
    if chans > 1 && count >= 2 * length {
        data.right = planar[length..2 * length].to_vec();
    }
    let Some(smp) = sample_from(&data) else {
        std::process::exit(1);
    };

    let mut notes: Vec<RefNote> = Vec::new();
    for arg in &a[9..] {
        // The C++ tool's sscanf("on=%d,%d,%f,%f,%f,%f") / sscanf("off=%d,%d"):
        // a note counts only when the first five conversions match.
        if let Some(v) = arg.strip_prefix("on=") {
            let mut pos = 0;
            let parsed = (|| {
                let at = scan_i_at(v, &mut pos)?;
                if !scan_comma(v, &mut pos) {
                    return None;
                }
                let key = scan_i_at(v, &mut pos)?;
                if !scan_comma(v, &mut pos) {
                    return None;
                }
                let vol = scan_f_at(v, &mut pos)?;
                if !scan_comma(v, &mut pos) {
                    return None;
                }
                let pan = scan_f_at(v, &mut pos)?;
                if !scan_comma(v, &mut pos) {
                    return None;
                }
                let pofs = scan_f_at(v, &mut pos)?;
                let mut ipan = 0.0f32;
                if scan_comma(v, &mut pos) {
                    if let Some(x) = scan_f_at(v, &mut pos) {
                        ipan = x as f32;
                    }
                }
                Some((at, key, vol, pan, pofs, ipan))
            })();
            if let Some((at, key, vol, pan, pofs, ipan)) = parsed {
                let key = key as i32;
                notes.push(RefNote {
                    start: at as i32,
                    release: -1,
                    note: NoteParams {
                        key,
                        final_vol: vol as f32,
                        final_pan: pan as f32,
                        final_pitch: 100.0 * key as f32 - 6000.0 + pofs as f32,
                        init_pan: ipan,
                    },
                });
            }
        } else if let Some(v) = arg.strip_prefix("off=") {
            let mut pos = 0;
            let parsed = (|| {
                let at = scan_i_at(v, &mut pos)?;
                if !scan_comma(v, &mut pos) {
                    return None;
                }
                let id = scan_i_at(v, &mut pos)?;
                Some((at, id))
            })();
            if let Some((at, id)) = parsed {
                if id >= 0 && id < notes.len() as i64 {
                    notes[id as usize].release = at as i32;
                }
            }
        }
    }

    let out = render_reference(&state, &smp, &notes, rate, tempo, taps, frames);
    let mut raw = Vec::with_capacity(out.len() * 4);
    for s in out {
        raw.extend_from_slice(&s.to_le_bytes());
    }
    let _ = std::fs::write(&a[8], raw);
}

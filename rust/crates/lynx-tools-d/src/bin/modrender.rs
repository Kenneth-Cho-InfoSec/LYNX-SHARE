// modrender: renders a tracker module (.mod .xm .s3m .it) with libxmp-lite's own player (round 190nw), the reference the
// module import's renders are compared with (scripts/flref_compare.py pair <this.wav> <LYNX's export.wav>).
// Usage: modrender <module> <out.wav> [--rate 44100] [--mix 100] [--interp nearest|linear|spline]
// 16-bit stereo PCM; the song once (stops where it would loop), as LYNX's export plays it.
//
// Port of tools/modrender.cpp, on lynx-xmp's port of libxmp-lite.

use lynx_xmp::{Context, XMP_INTERP_LINEAR, XMP_INTERP_NEAREST, XMP_INTERP_SPLINE, XMP_PLAYER_INTERP, XMP_PLAYER_MIX};

/// C `atoi`: leading whitespace/sign/digits prefix, 0 when there is none.
/// Saturates at the i32 bounds instead of overflowing (the C++ result there
/// is the implementation's `strtol` clamp feeding an `int`).
fn atoi(s: &str) -> i32 {
    let b = s.trim_start().as_bytes();
    let (sign, rest) = match b.first() {
        Some(b'-') => (-1i64, &b[1..]),
        Some(b'+') => (1, &b[1..]),
        _ => (1, b),
    };
    let mut v: i64 = 0;
    let mut any = false;
    for &c in rest {
        if c.is_ascii_digit() {
            v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
            any = true;
        } else {
            break;
        }
    }
    if any { (sign * v).clamp(i32::MIN as i64, i32::MAX as i64) as i32 } else { 0 }
}

fn main() {
    let a: Vec<String> = std::env::args_os().skip(1).map(|s| s.to_string_lossy().into_owned()).collect();
    if a.len() < 2 {
        eprintln!("usage: modrender <module> <out.wav> [--rate N] [--mix 0..100] [--interp nearest|linear|spline]");
        std::process::exit(2);
    }
    let (mut rate, mut mix, mut interp) = (44100, 100, XMP_INTERP_SPLINE);
    let mut i = 2;
    while i + 1 < a.len() {
        let (flag, v) = (&a[i], &a[i + 1]);
        match flag.as_str() {
            "--rate" => rate = atoi(v),
            "--mix" => mix = atoi(v),
            "--interp" => {
                interp = match v.as_str() {
                    "nearest" => XMP_INTERP_NEAREST,
                    "linear" => XMP_INTERP_LINEAR,
                    _ => XMP_INTERP_SPLINE,
                }
            }
            _ => {}
        }
        i += 2;
    }
    let mut ctx = Context::create();
    if ctx.load_module(&a[0]).is_err() {
        eprintln!("cannot load {}", a[0]);
        std::process::exit(1);
    }
    if ctx.start_player(rate, 0).is_err() {
        std::process::exit(1);
    }
    ctx.set_player(XMP_PLAYER_MIX, mix);
    ctx.set_player(XMP_PLAYER_INTERP, interp);
    let mut pcm: Vec<i16> = Vec::new();
    while ctx.play_frame() == 0 {
        let Some(fi) = ctx.get_frame_info() else { break };
        if fi.loop_count > 0 {
            break;
        }
        let n = (fi.buffer_size / 2).min(fi.buffer.len());
        pcm.extend_from_slice(&fi.buffer[..n]);
        if pcm.len() > (rate as usize) * 2 * 3600 {
            break;
        }
    }
    ctx.end_player();
    ctx.release_module();

    let bytes = (pcm.len() * 2) as u32;
    let mut out: Vec<u8> = Vec::with_capacity(44 + bytes as usize);
    let put16 = |out: &mut Vec<u8>, v: u16| out.extend_from_slice(&v.to_le_bytes());
    let put32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(b"RIFF");
    put32(&mut out, 36 + bytes);
    out.extend_from_slice(b"WAVEfmt ");
    put32(&mut out, 16);
    put16(&mut out, 1);
    put16(&mut out, 2);
    put32(&mut out, rate as u32);
    put32(&mut out, (rate as u32) * 4);
    put16(&mut out, 4);
    put16(&mut out, 16);
    out.extend_from_slice(b"data");
    put32(&mut out, bytes);
    for s in &pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    if std::fs::write(&a[1], out).is_err() {
        std::process::exit(1);
    }
    println!("{}: {:.2} s", a[1], pcm.len() as f64 / 2.0 / rate as f64);
}

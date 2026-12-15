// modrender: renders a tracker module (.mod .xm .s3m .it) with libxmp-lite's own player (round 190nw), the reference the
// module import's renders are compared with (scripts/flref_compare.py pair <this.wav> <LYNX's export.wav>).
// Usage: modrender <module> <out.wav> [--rate 44100] [--mix 100] [--interp nearest|linear|spline]
// 16-bit stereo PCM; the song once (stops where it would loop), as LYNX's export plays it.
//
// Port of tools/modrender.cpp, on lynx-xmp's Player (the libxmp calls' equivalent).

use std::io::Write;

use lynx_xmp::mixer::Interp;
use lynx_xmp::module::{ENV_FLT, ENV_ON};
use lynx_xmp::player::Player;
use lynx_xmp::{XMP_MAX_SRATE, XMP_MIN_SRATE};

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

fn put16(out: &mut impl Write, v: i32) {
    let _ = out.write_all(&[v as u8, (v >> 8) as u8]);
}

fn put32(out: &mut impl Write, v: u32) {
    let _ = out.write_all(&v.to_le_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: modrender <module> <out.wav> [--rate N] [--mix 0..100] [--interp nearest|linear|spline]");
        std::process::exit(2);
    }
    let (mut rate, mut mix, mut interp) = (44100i32, 100i32, Interp::Spline);
    let mut i = 2;
    while i + 1 < args.len() {
        let (a, v) = (args[i].as_str(), args[i + 1].as_str());
        match a {
            "--rate" => rate = atoi(v),
            "--mix" => mix = atoi(v),
            "--interp" => {
                interp = match v {
                    "nearest" => Interp::Nearest,
                    "linear" => Interp::Linear,
                    _ => Interp::Spline,
                }
            }
            _ => {}
        }
        i += 2;
    }

    // shortcut: lynx-xmp's Player defaults a missing pitch envelope to 32, so notes play
    // 0.32 semitones sharp; C get_envelope defaults it to 0. Mark envelope-less instruments
    // as filter envelopes (pitch bend skipped) until lynx-xmp fixes the default.
    let bytes = std::fs::read(&args[0]).ok();
    let module = bytes.as_deref().and_then(lynx_xmp::load_module_from_memory);
    let Some(mut module) = module else {
        eprintln!("cannot load {}", args[0]);
        std::process::exit(1);
    };
    if !(XMP_MIN_SRATE..=XMP_MAX_SRATE).contains(&rate) {
        std::process::exit(1);
    }
    for ins in &mut module.instruments {
        if ins.fei.flg & ENV_ON == 0 || ins.fei.npt == 0 {
            ins.fei.flg |= ENV_FLT;
        }
    }
    let mut player = Player::new(module, rate, interp, mix.clamp(0, 100));

    let mut pcm: Vec<i16> = Vec::new();
    let cap = (rate as i64 * 2 * 3600).max(0) as usize;
    while player.play_frame() == 0 {
        let fi = player.frame_info();
        if fi.loop_count > 0 {
            break;
        }
        pcm.extend_from_slice(&fi.buffer[..fi.buffer.len().min(fi.buffer_size / 2)]);
        if pcm.len() > cap {
            break;
        }
    }

    let Ok(mut f) = std::fs::File::create(&args[1]) else {
        std::process::exit(1);
    };
    let bytes = pcm.len() as u32 * 2;
    let _ = f.write_all(b"RIFF");
    put32(&mut f, 36 + bytes);
    let _ = f.write_all(b"WAVEfmt ");
    put32(&mut f, 16);
    put16(&mut f, 1);
    put16(&mut f, 2);
    put32(&mut f, rate as u32);
    put32(&mut f, (rate as u32).wrapping_mul(4));
    put16(&mut f, 4);
    put16(&mut f, 16);
    let _ = f.write_all(b"data");
    put32(&mut f, bytes);
    let mut buf = Vec::with_capacity(pcm.len() * 2);
    for v in &pcm {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    let _ = f.write_all(&buf);
    println!("{}: {:.2} s", args[1], pcm.len() as f64 / 2.0 / rate as f64);
}

//! The four module formats load and render: MOD, XM, S3M, IT.
//!
//! The module builders are ports of `tests/Tracker190nwTests.inc`'s
//! `modFile`, `xmFile`, `s3mFile` and `itFile`.

use lynx_xmp::{Context, Format, load_module_from_memory};

fn put_text(b: &mut Vec<u8>, s: &str, size: usize) {
    for i in 0..size {
        b.push(if i < s.len() { s.as_bytes()[i] } else { 0 });
    }
}
fn put16le(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put32le(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn wave(frames: usize) -> Vec<i8> {
    (0..frames)
        .map(|i| (100.0 * (2.0 * std::f64::consts::PI * i as f64 / frames as f64).sin()).round() as i8)
        .collect()
}

fn mod_file() -> Vec<u8> {
    let mut b = Vec::new();
    put_text(&mut b, "lynx mod", 20);
    for s in 0..31 {
        put_text(&mut b, if s == 0 { "sine" } else { "" }, 22);
        let words: u16 = if s == 0 { 32 } else { 0 };
        b.push((words >> 8) as u8);
        b.push(words as u8);
        b.push(0);
        b.push(if s == 0 { 64 } else { 0 });
        b.push(0);
        b.push(0);
        b.push(0);
        b.push(1);
    }
    b.push(2);
    b.push(127);
    for o in 0..128 {
        b.push(if o < 2 { o as u8 } else { 0 });
    }
    put_text(&mut b, "M.K.", 4);
    let mut patterns = vec![0u8; 2 * 64 * 4 * 4];
    let cell = |p: &mut [u8], pattern: usize, row: usize, channel: usize, sample: u8, period: u16, fx: u8, param: u8| {
        let o = ((pattern * 64 + row) * 4 + channel) * 4;
        p[o] = (sample & 0xf0) | ((period >> 8) & 0x0f) as u8;
        p[o + 1] = period as u8;
        p[o + 2] = ((sample & 15) << 4) | fx;
        p[o + 3] = param;
    };
    cell(&mut patterns, 0, 0, 0, 1, 428, 0xf, 0x03);
    cell(&mut patterns, 0, 4, 0, 1, 339, 0, 0);
    cell(&mut patterns, 0, 6, 2, 1, 428, 0x0, 0x47);
    cell(&mut patterns, 0, 8, 0, 0, 0, 0xc, 0x20);
    cell(&mut patterns, 0, 16, 3, 0, 0, 0xd, 0x00);
    cell(&mut patterns, 1, 0, 1, 1, 381, 0xe, 0xc2);
    cell(&mut patterns, 1, 8, 1, 1, 428, 0xe, 0xd1);
    b.extend_from_slice(&patterns);
    for v in wave(64) {
        b.push(v as u8);
    }
    b
}

fn xm_file() -> Vec<u8> {
    let mut b = Vec::new();
    put_text(&mut b, "Extended Module: ", 17);
    put_text(&mut b, "lynx xm", 20);
    b.push(0x1a);
    put_text(&mut b, "LYNX test", 20);
    put16le(&mut b, 0x0104);
    put32le(&mut b, 276);
    put16le(&mut b, 1);
    put16le(&mut b, 0); // restart (u16, as FT2 writes it)
    put16le(&mut b, 2);
    put16le(&mut b, 1);
    put16le(&mut b, 1);
    put16le(&mut b, 1);
    put16le(&mut b, 6);
    put16le(&mut b, 125);
    for _ in 0..256 {
        b.push(0);
    }
    put32le(&mut b, 9);
    b.push(0);
    put16le(&mut b, 8);
    put16le(&mut b, 8 * 2 * 5);
    let mut cells = vec![0u8; 8 * 2 * 5];
    let cell = |c: &mut [u8], row: usize, ch: usize, note: u8, ins: u8, vol: u8, fx: u8, param: u8| {
        let o = (row * 2 + ch) * 5;
        c[o] = note;
        c[o + 1] = ins;
        c[o + 2] = vol;
        c[o + 3] = fx;
        c[o + 4] = param;
    };
    cell(&mut cells, 0, 0, 49, 1, 0x10 + 32, 0, 0);
    cell(&mut cells, 0, 1, 61, 1, 0, 0x8, 0xff);
    cell(&mut cells, 2, 0, 97, 0, 0, 0, 0);
    b.extend_from_slice(&cells);

    let start = b.len();
    put32le(&mut b, 263);
    put_text(&mut b, "two zones", 22);
    b.push(0);
    put16le(&mut b, 2);
    put32le(&mut b, 40);
    for k in 0..96 {
        b.push(if k < 48 { 0 } else { 1 });
    }
    for _ in 0..96 {
        b.push(0);
    }
    for _ in 0..16 {
        b.push(0);
    }
    put16le(&mut b, 0);
    while b.len() < start + 263 {
        b.push(0);
    }
    for s in 0..2 {
        put32le(&mut b, 32);
        put32le(&mut b, 0);
        put32le(&mut b, 0);
        b.push(64);
        b.push(0);
        b.push(0);
        b.push(128);
        b.push(if s == 0 { 0 } else { 12 });
        b.push(0);
        put_text(&mut b, if s == 0 { "low" } else { "high" }, 22);
    }
    for _ in 0..2 {
        let mut last = 0i8;
        for v in wave(32) {
            b.push((v as i8).wrapping_sub(last) as u8);
            last = v;
        }
    }
    b
}

fn s3m_file() -> Vec<u8> {
    let mut b = Vec::new();
    put_text(&mut b, "lynx s3m", 28);
    b.push(0x1a);
    b.push(16);
    b.push(0);
    b.push(0);
    put16le(&mut b, 2);
    put16le(&mut b, 1);
    put16le(&mut b, 1);
    put16le(&mut b, 0);
    put16le(&mut b, 0x1320);
    put16le(&mut b, 2);
    put_text(&mut b, "SCRM", 4);
    b.push(64);
    b.push(6);
    b.push(125);
    b.push(0xb0);
    b.push(0);
    b.push(0);
    for _ in 0..8 {
        b.push(0);
    }
    put16le(&mut b, 0);
    for c in 0..32 {
        b.push(if c == 0 { 0 } else if c == 1 { 8 } else { 255 });
    }
    b.push(0);
    b.push(255);
    put16le(&mut b, 0x70 / 16);
    put16le(&mut b, 0xc0 / 16);
    while b.len() < 0x70 {
        b.push(0);
    }
    b.push(1);
    put_text(&mut b, "sine.raw", 12);
    b.push(0);
    put16le(&mut b, 0x200 / 16);
    put32le(&mut b, 64);
    put32le(&mut b, 0);
    put32le(&mut b, 0);
    b.push(64);
    b.push(0);
    b.push(0);
    b.push(0);
    put32le(&mut b, 8363);
    for _ in 0..12 {
        b.push(0);
    }
    put_text(&mut b, "sine", 28);
    put_text(&mut b, "SCRS", 4);
    while b.len() < 0xc0 {
        b.push(0);
    }
    let mut p = Vec::new();
    p.push(0x20);
    p.push(0x40);
    p.push(1);
    p.push(0x20 | 0x80 | 1);
    p.push(0x49);
    p.push(1);
    p.push(1);
    p.push(3);
    p.push(0);
    p.push(0);
    p.push(0x20);
    p.push(254);
    p.push(0);
    p.push(0);
    for _ in 3..64 {
        p.push(0);
    }
    put16le(&mut b, p.len() as u16 + 2);
    b.extend_from_slice(&p);
    while b.len() < 0x200 {
        b.push(0);
    }
    for v in wave(64) {
        b.push((v as i16 + 128) as u8);
    }
    b
}

fn it_file() -> Vec<u8> {
    let mut b = Vec::new();
    put_text(&mut b, "IMPM", 4);
    put_text(&mut b, "lynx it", 26);
    put16le(&mut b, 0x0410);
    put16le(&mut b, 2);
    put16le(&mut b, 0);
    put16le(&mut b, 1);
    put16le(&mut b, 1);
    put16le(&mut b, 0x0214);
    put16le(&mut b, 0x0214);
    put16le(&mut b, 1 | 8);
    put16le(&mut b, 0);
    b.push(128);
    b.push(48);
    b.push(6);
    b.push(150);
    b.push(128);
    b.push(0);
    put16le(&mut b, 0);
    put32le(&mut b, 0);
    put32le(&mut b, 0);
    for c in 0..64 {
        b.push(if c == 0 { 0 } else if c == 1 { 64 } else { 128 + 32 });
    }
    for _ in 0..64 {
        b.push(64);
    }
    b.push(0);
    b.push(255);
    let sample_at = 0xc0 + 2 + 4 + 4;
    let pattern_at = sample_at + 0x50;
    put32le(&mut b, sample_at as u32);
    put32le(&mut b, pattern_at as u32);
    let mut p = Vec::new();
    p.push(0x81);
    p.push(1 | 2);
    p.push(60);
    p.push(1);
    p.push(0x82);
    p.push(1 | 2 | 8);
    p.push(60);
    p.push(1);
    p.push(19);
    p.push(0xd3);
    p.push(0);
    p.push(0);
    p.push(0x81);
    p.push(1);
    p.push(254);
    p.push(0x82);
    p.push(1);
    p.push(255);
    p.push(0);
    for _ in 3..8 {
        p.push(0);
    }
    let data_at = pattern_at + 8 + p.len();
    put_text(&mut b, "IMPS", 4);
    put_text(&mut b, "sine.raw", 12);
    b.push(0);
    b.push(64);
    b.push(1);
    b.push(64);
    put_text(&mut b, "sine", 26);
    b.push(1);
    b.push(0);
    put32le(&mut b, 64);
    put32le(&mut b, 0);
    put32le(&mut b, 0);
    put32le(&mut b, 16726);
    put32le(&mut b, 0);
    put32le(&mut b, 0);
    put32le(&mut b, data_at as u32);
    b.push(0);
    b.push(0);
    b.push(0);
    b.push(0);
    put16le(&mut b, p.len() as u16);
    put16le(&mut b, 8);
    put32le(&mut b, 0);
    b.extend_from_slice(&p);
    for v in wave(64) {
        b.push(v as u8);
    }
    b
}

fn render(bytes: &[u8], frames: usize) -> Vec<i16> {
    let mut ctx = Context::create();
    ctx.load_module_from_memory(bytes).expect("loads");
    ctx.start_player(44100, 0).expect("starts");
    let mut out = Vec::new();
    for _ in 0..frames {
        ctx.play_frame();
        out.extend_from_slice(&ctx.get_frame_info().unwrap().buffer);
    }
    out
}

fn rms(x: &[i16]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64).sqrt()
}

fn check(name: &str, bytes: &[u8], format: Format) {
    let m = load_module_from_memory(bytes).unwrap_or_else(|| panic!("{name}: loads"));
    assert_eq!(m.format, format, "{name}");
    assert!(m.chn >= 1, "{name}: channels");
    assert!(!m.patterns.is_empty(), "{name}: patterns");
    assert!(!m.ord.is_empty(), "{name}: orders");
    let out = render(bytes, 30);
    assert!(!out.is_empty(), "{name}: output");
    assert!(rms(&out) > 10.0, "{name}: silent (rms {})", rms(&out));
}

#[test]
fn mod_loads_and_plays() {
    check("mod", &mod_file(), Format::Mod);
}

#[test]
fn xm_loads_and_plays() {
    check("xm", &xm_file(), Format::Xm);
}

#[test]
fn s3m_loads_and_plays() {
    check("s3m", &s3m_file(), Format::S3m);
}

#[test]
fn it_loads_and_plays() {
    check("it", &it_file(), Format::It);
}

/// IT sample header byte 17 is gvl (C ish.gvl), clamped to 64 for subs.
#[test]
fn it_sample_gvl_parsed_and_clamped() {
    let mut b = it_file();
    let at = b.windows(4).position(|w| w == b"IMPS").expect("IMPS header");
    b[at + 17] = 48;
    let m = load_module_from_memory(&b).expect("loads");
    assert_eq!(m.samples[0].gvl, 48);

    b[at + 17] = 200;
    let m = load_module_from_memory(&b).expect("loads");
    assert_eq!(m.samples[0].gvl, 64);
}

#[test]
fn all_interpolation_modes_work() {
    for mode in [lynx_xmp::XMP_INTERP_NEAREST, lynx_xmp::XMP_INTERP_LINEAR, lynx_xmp::XMP_INTERP_SPLINE] {
        let mut ctx = Context::create();
        ctx.load_module_from_memory(&xm_file()).unwrap();
        ctx.start_player(44100, 0).unwrap();
        ctx.set_player(lynx_xmp::XMP_PLAYER_INTERP, mode);
        let mut energy = 0.0;
        for _ in 0..20 {
            ctx.play_frame();
            energy += rms(&ctx.get_frame_info().unwrap().buffer);
        }
        assert!(energy > 0.0, "mode {mode} produced no sound");
    }
}

#[test]
fn seek_moves_to_an_order() {
    let mut ctx = Context::create();
    ctx.load_module_from_memory(&mod_file()).unwrap();
    ctx.start_player(44100, 0).unwrap();
    ctx.seek(1);
    ctx.play_frame();
    let info = ctx.get_frame_info().unwrap();
    assert_eq!(info.pos, 1);
}

#[test]
fn truncated_and_corrupt_modules_do_not_panic() {
    let files = [mod_file(), xm_file(), s3m_file(), it_file()];
    for bytes in &files {
        for cut in (0..bytes.len()).step_by(23) {
            let t = &bytes[..cut];
            if let Some(_m) = load_module_from_memory(t) {
                let mut ctx = Context::create();
                if ctx.load_module_from_memory(t).is_ok() && ctx.start_player(44100, 0).is_ok() {
                    for _ in 0..5 {
                        ctx.play_frame();
                    }
                }
            }
        }
        // flip bytes in a valid module
        for i in (0..bytes.len()).step_by(31) {
            let mut c = bytes.clone();
            c[i] ^= 0xa5;
            if let Some(_m) = load_module_from_memory(&c) {
                let mut ctx = Context::create();
                if ctx.load_module_from_memory(&c).is_ok() && ctx.start_player(44100, 0).is_ok() {
                    for _ in 0..5 {
                        ctx.play_frame();
                    }
                }
            }
        }
    }
}

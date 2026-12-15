//! Renders short modules, checks length / spectrum / determinism, and compares
//! with the C libxmp-lite build when one is available.

use std::path::PathBuf;
use std::process::Command;

use lynx_xmp::{
    Context, XMP_ERROR_INVALID, XMP_ERROR_STATE, XMP_INTERP_LINEAR, XMP_PLAYER_AMP,
    XMP_PLAYER_INTERP, XMP_PLAYER_MIX, XMP_PLAYER_VOLUME, load_module_from_memory,
};

/// A small 4-channel ProTracker module: one looping square sample, a C-3 note
/// on row 0 and a volume-0 command on row 32.
pub fn make_mod() -> Vec<u8> {
    let mut b = vec![0u8; 1084];
    b[..9].copy_from_slice(b"test.mod ");
    // sample 1: 128 bytes, full loop, volume 64
    let h = 20;
    b[h..h + 6].copy_from_slice(b"square");
    b[h + 22..h + 24].copy_from_slice(&64u16.to_be_bytes()); // length in words
    b[h + 25] = 64; // volume
    b[h + 26..h + 28].copy_from_slice(&0u16.to_be_bytes()); // loop start
    b[h + 28..h + 30].copy_from_slice(&64u16.to_be_bytes()); // loop length
    b[950] = 1; // song length
    b[951] = 0; // restart
    b[1080..1084].copy_from_slice(b"M.K.");

    // pattern 0: 64 rows x 4 channels
    let mut pat = vec![0u8; 64 * 4 * 4];
    let put = |pat: &mut [u8], row: usize, ch: usize, a: u8, bb: u8, c: u8, d: u8| {
        let o = (row * 4 + ch) * 4;
        pat[o] = a;
        pat[o + 1] = bb;
        pat[o + 2] = c;
        pat[o + 3] = d;
    };
    // period 428 (C-3), instrument 1
    put(&mut pat, 0, 0, 0x01, 0xac, 0x10, 0x00);
    // set volume 0
    put(&mut pat, 32, 0, 0x00, 0x00, 0x0c, 0x00);
    b.extend_from_slice(&pat);

    // sample data: square wave
    for i in 0..128 {
        b.push(if (i / 16) % 2 == 0 { 80u8 } else { 0u8.wrapping_sub(80) });
    }
    b
}

fn render(bytes: &[u8], rate: i32, max_frames: usize) -> (Vec<i16>, usize, i32) {
    let mut ctx = Context::create();
    ctx.load_module_from_memory(bytes).expect("loads");
    ctx.start_player(rate, 0).expect("starts");
    ctx.set_player(XMP_PLAYER_INTERP, XMP_INTERP_LINEAR);
    ctx.set_player(XMP_PLAYER_MIX, 100);
    let mut out = Vec::new();
    let mut frames = 0;
    let mut info;
    loop {
        ctx.play_frame();
        info = ctx.get_frame_info().unwrap();
        out.extend_from_slice(&info.buffer);
        frames += 1;
        if info.loop_count > 0 || frames > max_frames {
            break;
        }
    }
    (out, info.loop_count as usize, frames as i32)
}

fn rms(x: &[i16]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64).sqrt()
}

fn wav_i16(bytes: &[u8]) -> Vec<i16> {
    if bytes.len() < 44 {
        return Vec::new();
    }
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        if id == b"data" {
            return bytes[pos + 8..(pos + 8 + len).min(bytes.len())]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
        }
        pos += 8 + len + (len & 1);
    }
    Vec::new()
}

fn cpp_modrender() -> Option<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let lib = root.join("build-cpp/liblibxmp_lite.a");
    let tool = root.join("tools/modrender.cpp");
    let inc = root.join("third_party/libxmp-lite/include/libxmp-lite");
    if !lib.exists() || !tool.exists() {
        return None;
    }
    let out = std::env::temp_dir().join(format!("modrender-{}", std::process::id()));
    let st = Command::new("g++")
        .args(["-std=c++17", "-O2", "-I"])
        .arg(&inc)
        .arg(&tool)
        .arg(&lib)
        .args(["-lpthread", "-o"])
        .arg(&out)
        .status()
        .ok()?;
    st.success().then_some(out)
}

fn norm_correlation(a: &[i16], b: &[i16]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let ma = a[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let mb = b[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let x = a[i] as f64 - ma;
        let y = b[i] as f64 - mb;
        cov += x * y;
        va += x * x;
        vb += y * y;
    }
    cov / (va * vb).sqrt().max(1e-12)
}

/// Coarse magnitude spectrum: a naive DFT of the first 2048 mono samples at 64 bins.
fn spectrum(x: &[i16]) -> Vec<f64> {
    let n = x.len().min(2048);
    if n == 0 {
        return vec![0.0; 64];
    }
    let mono: Vec<f64> = x[..n].chunks_exact(2).map(|c| (c[0] as f64 + c[1] as f64) * 0.5).collect();
    (1..=64)
        .map(|k| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &v) in mono.iter().enumerate() {
                let ph = std::f64::consts::TAU * k as f64 * i as f64 / n as f64;
                re += v * ph.cos();
                im -= v * ph.sin();
            }
            (re * re + im * im).sqrt()
        })
        .collect()
}

fn spectrum_similarity(a: &[f64], b: &[f64]) -> f64 {
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for i in 0..a.len().min(b.len()) {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    dot / (na * nb).sqrt().max(1e-12)
}

#[test]
fn renders_a_mod_with_sound_and_ends() {
    let bytes = make_mod();
    let (out, loops, _) = render(&bytes, 44100, 2000);
    assert!(!out.is_empty());
    assert!(rms(&out) > 100.0, "rms {}", rms(&out));
    assert_eq!(loops, 1, "the order list loops after the pattern");
    // 64 rows * 6 ticks * 882 samples * 2 channels, within a row.
    let expected = 64 * 6 * 882 * 2;
    assert!((out.len() as i64 - expected as i64).abs() < 12000, "length {}", out.len());
}

#[test]
fn render_is_deterministic() {
    let bytes = make_mod();
    let a = render(&bytes, 44100, 2000).0;
    let b = render(&bytes, 44100, 2000).0;
    assert_eq!(a, b);
}

#[test]
fn different_rates_change_the_length() {
    let bytes = make_mod();
    let a = render(&bytes, 22050, 4000).0;
    let b = render(&bytes, 44100, 4000).0;
    let ra = a.len() as f64 / 22050.0;
    let rb = b.len() as f64 / 44100.0;
    assert!((ra - rb).abs() < 0.05, "{ra} vs {rb}");
}

#[test]
fn matches_the_c_modrender() {
    let Some(cpp) = cpp_modrender() else {
        eprintln!("skipped: build-cpp/liblibxmp_lite.a not built");
        return;
    };
    let bytes = make_mod();
    let dir = std::env::temp_dir();
    let mod_path = dir.join(format!("parity-{}.mod", std::process::id()));
    let wav_path = dir.join(format!("parity-{}.wav", std::process::id()));
    std::fs::write(&mod_path, &bytes).unwrap();
    let st = Command::new(&cpp)
        .arg(&mod_path)
        .arg(&wav_path)
        .arg("--rate")
        .arg("44100")
        .arg("--interp")
        .arg("linear")
        .status()
        .unwrap();
    assert!(st.success());
    let cpp_pcm = wav_i16(&std::fs::read(&wav_path).unwrap());
    let (rust_pcm, _, _) = render(&bytes, 44100, 2000);

    let lr = rust_pcm.len();
    let lc = cpp_pcm.len();
    assert!(((lr as f64 - lc as f64).abs() / lc.max(1) as f64) < 0.05, "length {lr} vs {lc}");
    let corr = norm_correlation(&rust_pcm, &cpp_pcm);
    let maxdiff = rust_pcm.iter().zip(&cpp_pcm).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap_or(0);
    eprintln!("PARITY len_r={lr} len_c={lc} corr={corr:.6} spec={:.6} maxdiff={maxdiff} rms_r={:.2} rms_c={:.2}", spectrum_similarity(&spectrum(&rust_pcm), &spectrum(&cpp_pcm)), rms(&rust_pcm), rms(&cpp_pcm));
    eprintln!("RUST0 {:?}", &rust_pcm[..40.min(rust_pcm.len())]);
    eprintln!("CPP0 {:?}", &cpp_pcm[..40.min(cpp_pcm.len())]);
    // best lag correlation over +-2000 samples (mono-ish, all channels)
    let mut best = (f64::NEG_INFINITY, 0i32);
    for lag in -2000i32..2000 {
        let (mut cov, mut va, mut vb) = (0.0f64, 0.0f64, 0.0f64);
        let n = 20000usize;
        for i in 0..n {
            let j = i as i32 + lag;
            if j < 0 || j as usize >= cpp_pcm.len() || i >= rust_pcm.len() { continue; }
            let x = rust_pcm[i] as f64; let y = cpp_pcm[j as usize] as f64;
            cov += x * y; va += x * x; vb += y * y;
        }
        let c = cov / (va * vb).sqrt().max(1e-12);
        if c > best.0 { best = (c, lag); }
    }
    eprintln!("BESTLAG corr={:.4} lag={}", best.0, best.1);
    let crossings = |x: &[i16]| -> Vec<usize> { let mut v = Vec::new(); let mut prev = 0i32; for (i, &s) in x.iter().step_by(2).enumerate() { let cur = if s > 100 { 1 } else if s < -100 { -1 } else { prev }; if cur != 0 && prev != 0 && cur != prev { v.push(i); } if cur != 0 { prev = cur; } } v };
    eprintln!("RUSTX {:?}", &crossings(&rust_pcm)[..20.min(crossings(&rust_pcm).len())]);
    eprintln!("CPPX {:?}", &crossings(&cpp_pcm)[..20.min(crossings(&cpp_pcm).len())]);
    eprintln!("RUST@200 {:?} CPP@200 {:?}", &rust_pcm[400..420.min(rust_pcm.len())], &cpp_pcm[400..420.min(cpp_pcm.len())]);
    assert!(corr > 0.9, "correlation {corr}");
    let spec = spectrum_similarity(&spectrum(&rust_pcm), &spectrum(&cpp_pcm));
    assert!(spec > 0.95, "spectrum similarity {spec}");
    // Gain parity: C finalvol chain vs Rust product-of-ratios (was 2.005x).
    let ratio = rms(&rust_pcm) / rms(&cpp_pcm);
    assert!((0.9..1.1).contains(&ratio), "rms ratio {ratio}");
    let _ = std::fs::remove_file(mod_path);
    let _ = std::fs::remove_file(wav_path);
    let _ = std::fs::remove_file(cpp);
}

/// C xmp_set_player (control.c): MIX accepts -100..100 (negative inverts pan),
/// VOLUME (master_vol) accepts 0..200, both require the playing state;
/// out-of-range values are rejected, not clamped.
#[test]
fn set_player_ranges_and_state_match_c() {
    let mut ctx = Context::create();
    ctx.load_module_from_memory(&make_mod()).unwrap();
    assert_eq!(ctx.set_player(XMP_PLAYER_MIX, 100), XMP_ERROR_STATE);
    assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, 100), XMP_ERROR_STATE);
    ctx.start_player(44100, 0).unwrap();
    assert_eq!(ctx.set_player(XMP_PLAYER_MIX, -100), 0);
    assert_eq!(ctx.set_player(XMP_PLAYER_MIX, 100), 0);
    assert_eq!(ctx.set_player(XMP_PLAYER_MIX, 101), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_MIX, -101), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, 0), 0);
    assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, 200), 0);
    assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, 201), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, -1), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_INTERP, 3), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_INTERP, XMP_INTERP_LINEAR), 0);
}

/// C process_volume: `finalvol * master_vol / 100` — VOLUME=50 halves the gain.
#[test]
fn master_volume_scales_gain() {
    let render_vol = |vol: i32| {
        let mut ctx = Context::create();
        ctx.load_module_from_memory(&make_mod()).unwrap();
        ctx.start_player(44100, 0).unwrap();
        assert_eq!(ctx.set_player(XMP_PLAYER_VOLUME, vol), 0);
        let mut out = Vec::new();
        for _ in 0..40 {
            ctx.play_frame();
            out.extend_from_slice(&ctx.get_frame_info().unwrap().buffer);
        }
        rms(&out)
    };
    let full = render_vol(100);
    let half = render_vol(50);
    let ratio = half / full;
    assert!((0.45..0.55).contains(&ratio), "ratio {ratio} (full {full}, half {half})");
    assert_eq!(render_vol(0), 0.0);
}

/// C xmp_channel_vol (control.c): returns the previous value, defaults to
/// 100 at start, rejects bad channels, out-of-range vol leaves it unchanged.
#[test]
fn channel_vol_api_matches_c() {
    let mut ctx = Context::create();
    ctx.load_module_from_memory(&make_mod()).unwrap();
    assert_eq!(ctx.channel_vol(0, 50), XMP_ERROR_STATE);
    ctx.start_player(44100, 0).unwrap();
    assert_eq!(ctx.channel_vol(-1, 50), XMP_ERROR_INVALID);
    assert_eq!(ctx.channel_vol(64, 50), XMP_ERROR_INVALID);
    assert_eq!(ctx.channel_vol(0, 50), 100); // previous default
    assert_eq!(ctx.channel_vol(0, 101), 50); // out of range: unchanged, prev returned
    assert_eq!(ctx.channel_vol(0, -1), 50); // query form
    assert_eq!(ctx.channel_vol(0, 0), 50);
    assert_eq!(ctx.channel_vol(1, 30), 100); // other channels untouched
}

/// C process_volume: `finalvol * channel_vol / 100` per channel.
#[test]
fn channel_vol_scales_gain() {
    let render_chvol = |chn: i32, vol: i32| {
        let mut ctx = Context::create();
        ctx.load_module_from_memory(&make_mod()).unwrap();
        ctx.start_player(44100, 0).unwrap();
        ctx.channel_vol(chn, vol);
        let mut out = Vec::new();
        for _ in 0..40 {
            ctx.play_frame();
            out.extend_from_slice(&ctx.get_frame_info().unwrap().buffer);
        }
        rms(&out)
    };
    let full = render_chvol(0, 100);
    let half = render_chvol(0, 50);
    let ratio = half / full;
    assert!((0.45..0.55).contains(&ratio), "ratio {ratio} (full {full}, half {half})");
    // make_mod sounds only on channel 0: muting another channel changes nothing.
    assert_eq!(render_chvol(1, 0), full);
    assert_eq!(render_chvol(0, 0), 0.0);
}

/// C xmp_set_player AMP (control.c): 0..3 accepted while playing, others
/// rejected; C downmix doubles output per amp step (shift 12-amp).
#[test]
fn amp_scales_gain_and_validates() {
    let render_amp = |amp: i32| {
        let mut ctx = Context::create();
        ctx.load_module_from_memory(&make_mod()).unwrap();
        assert_eq!(ctx.set_player(XMP_PLAYER_AMP, amp), XMP_ERROR_STATE);
        ctx.start_player(44100, 0).unwrap();
        assert_eq!(ctx.set_player(XMP_PLAYER_AMP, amp), 0);
        let mut out = Vec::new();
        for _ in 0..40 {
            ctx.play_frame();
            out.extend_from_slice(&ctx.get_frame_info().unwrap().buffer);
        }
        rms(&out)
    };
    let r1 = render_amp(1);
    let r0 = render_amp(0);
    assert!((0.45..0.55).contains(&(r0 / r1)), "amp0 ratio {}", r0 / r1);
    let r2 = render_amp(2);
    assert!((1.9..2.1).contains(&(r2 / r1)), "amp2 ratio {}", r2 / r1);
    // Amp 3 is 4x but the square peaks clip at full scale (amp1 peak ≈0.31 FS).
    let r3 = render_amp(3);
    assert!((2.8..4.01).contains(&(r3 / r1)), "amp3 ratio {}", r3 / r1);

    let mut ctx = Context::create();
    ctx.load_module_from_memory(&make_mod()).unwrap();
    ctx.start_player(44100, 0).unwrap();
    assert_eq!(ctx.set_player(XMP_PLAYER_AMP, -1), XMP_ERROR_INVALID);
    assert_eq!(ctx.set_player(XMP_PLAYER_AMP, 4), XMP_ERROR_INVALID);
}

#[test]
fn loads_all_four_formats() {
    // a MOD and the three other formats' magic; the loaders must either load or
    // reject them without panicking.
    let bytes = make_mod();
    assert!(load_module_from_memory(&bytes).is_some());
    for hdr in [b"Extended Module: ".as_slice(), b"IMPM", b"SCRM"] {
        let mut b = vec![0u8; 64];
        b[..hdr.len()].copy_from_slice(hdr);
        let _ = load_module_from_memory(&b);
    }
}

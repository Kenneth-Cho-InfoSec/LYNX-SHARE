// Cross-language parity: the Rust oggdecode / modrender / fruitkickrender against the C++ tools of the
// same name. Each C++ binary is compiled on the fly against the libraries in build-cpp when present
// (the same recipes as ../scripts/build-local.sh and lynx-xmp's render parity test); skipped otherwise.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "lynx-tools-parity-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        name
    ))
}

fn inc(r: &Path, sub: &str) -> String {
    format!("-I{}", r.join(sub).display())
}

fn compile(name: &str, args: Vec<String>, lib: &str) -> Option<PathBuf> {
    let out = temp(name);
    if !root().join(lib).exists() {
        return None;
    }
    let mut cmd = Command::new("g++");
    cmd.args(["-O2"]).args(&args).args(["-o"]).arg(&out);
    let st = cmd.status().ok()?;
    st.success().then_some(out)
}

fn run(bin: &Path, args: &[&str]) -> (Vec<u8>, Vec<u8>, Option<i32>) {
    let out = Command::new(bin).args(args).output().unwrap();
    (out.stdout, out.stderr, out.status.code())
}

#[test]
fn oggdecode_matches_cpp_on_failures_and_metadata() {
    let r = root();
    let Some(cpp) = compile(
        "oggdecode",
        vec![
            "-std=c++17".into(), inc(&r, "src"),
            inc(&r, "third_party/vorbis/include"),
            r.join("tools/oggdecode.cpp").display().to_string(),
            r.join("src/core/OggVorbis.cpp").display().to_string(),
            r.join("build-cpp/libvorbis_decoder.a").display().to_string(),
        ],
        "build-cpp/libvorbis_decoder.a",
    ) else {
        eprintln!("skipped: libvorbis_decoder.a not built");
        return;
    };
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_oggdecode"));
    let tone = r.join("rust/crates/lynx-codecs/tests/fixtures/tone.ogg");

    // FAIL lines and exit codes are byte-exact
    for args in [vec!["/nonexistent/nope.ogg"]] {
        let (cs, ce, cc) = run(&cpp, &args);
        let (rs, re, rc) = run(&rust, &args);
        assert_eq!((cs, ce, cc), (rs, re, rc), "args {args:?}");
    }

    // success: frames/channels/rate/path identical; the hash is over samples that differ within the
    // decoder's documented tolerance (lynx-codecs oggvorbis: below 1e-3 vs the C decoder)
    let (cs, _, _) = run(&cpp, &[tone.to_str().unwrap()]);
    let (rs, _, _) = run(&rust, &[tone.to_str().unwrap()]);
    let (ch, rh) = (String::from_utf8(cs).unwrap(), String::from_utf8(rs).unwrap());
    let tail = |s: &str| s.trim_end().split_once(" | ").unwrap().1.to_string();
    fn fields(s: &str) -> Vec<&str> {
        let f: Vec<&str> = s.trim_end().split_once(" | ").unwrap().0.split_whitespace().collect();
        assert_eq!(f[0], "H");
        assert_eq!(f[1].len(), 16);
        f[2..5].to_vec()
    }
    assert_eq!(tail(&ch), tail(&rh));
    assert_eq!(fields(&ch), fields(&rh));

    // -o planar output: identical length, samples within 1e-3
    let (co, ro) = (temp("cpp.f32"), temp("rust.f32"));
    run(&cpp, &["-o", co.to_str().unwrap(), tone.to_str().unwrap()]);
    run(&rust, &["-o", ro.to_str().unwrap(), tone.to_str().unwrap()]);
    let (cb, rb) = (std::fs::read(&co).unwrap(), std::fs::read(&ro).unwrap());
    assert_eq!(cb.len(), rb.len());
    let max_diff = cb
        .chunks_exact(4)
        .zip(rb.chunks_exact(4))
        .map(|(a, b)| {
            (f32::from_le_bytes([a[0], a[1], a[2], a[3]]) - f32::from_le_bytes([b[0], b[1], b[2], b[3]])).abs()
        })
        .fold(0.0f32, f32::max);
    assert!(max_diff < 1e-3, "max sample difference {max_diff}");
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(co);
    let _ = std::fs::remove_file(ro);
}

// The 4-channel ProTracker module of tests/modrender.rs (lynx-xmp's fixture recipe).
fn make_mod() -> Vec<u8> {
    let mut b = vec![0u8; 1084];
    b[..9].copy_from_slice(b"test.mod ");
    let h = 20;
    b[h..h + 6].copy_from_slice(b"square");
    b[h + 22..h + 24].copy_from_slice(&64u16.to_be_bytes());
    b[h + 25] = 64;
    b[h + 28..h + 30].copy_from_slice(&64u16.to_be_bytes());
    b[950] = 1;
    b[1080..1084].copy_from_slice(b"M.K.");
    let mut pat = vec![0u8; 64 * 4 * 4];
    pat[0] = 0x01;
    pat[1] = 0xac;
    pat[2] = 0x10;
    pat[(32 * 4) * 4 + 2] = 0x0c;
    b.extend_from_slice(&pat);
    for i in 0..128 {
        b.push(if (i / 16) % 2 == 0 { 80u8 } else { 0u8.wrapping_sub(80) });
    }
    b
}

fn wav_data(b: &[u8]) -> Vec<i16> {
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let len = u32::from_le_bytes([b[pos + 4], b[pos + 5], b[pos + 6], b[pos + 7]]) as usize;
        if &b[pos..pos + 4] == b"data" {
            return b[pos + 8..(pos + 8 + len).min(b.len())]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
        }
        pos += 8 + len + (len & 1);
    }
    Vec::new()
}

fn correlation(a: &[i16], b: &[i16]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let (ma, mb) = (
        a[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64,
        b[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64,
    );
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        cov += (a[i] as f64 - ma) * (b[i] as f64 - mb);
        va += (a[i] as f64 - ma).powi(2);
        vb += (b[i] as f64 - mb).powi(2);
    }
    cov / (va * vb).sqrt().max(1e-12)
}

#[test]
fn modrender_matches_cpp_modrender() {
    let r = root();
    let Some(cpp) = compile(
        "modrender",
        vec![
            "-std=c++17".into(), inc(&r, "third_party/libxmp-lite/include/libxmp-lite"),
            r.join("tools/modrender.cpp").display().to_string(),
            r.join("build-cpp/liblibxmp_lite.a").display().to_string(),
            "-lpthread".into(),
        ],
        "build-cpp/liblibxmp_lite.a",
    ) else {
        eprintln!("skipped: liblibxmp_lite.a not built");
        return;
    };
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_modrender"));

    // usage / cannot-load: byte-exact stderr and exit codes
    for (args, out) in [(vec![], ""), (vec!["/nonexistent/nope.mod"], "x.wav")] {
        let mut a = args.clone();
        if !out.is_empty() {
            a.push(out);
        }
        let (cs, ce, cc) = run(&cpp, &a);
        let (rs, re, rc) = run(&rust, &a);
        assert_eq!((cs, ce, cc), (rs, re, rc), "args {a:?}");
    }

    let module = temp("p.mod");
    std::fs::write(&module, make_mod()).unwrap();
    let (cw, rw) = (temp("cpp.wav"), temp("rust.wav"));
    let extra = ["--rate", "44100", "--interp", "linear"];
    let (cs, ce, cc) = run(&cpp, &[module.to_str().unwrap(), cw.to_str().unwrap(), extra[0], extra[1], extra[2], extra[3]]);
    let (rs, re, rc) = run(&rust, &[module.to_str().unwrap(), rw.to_str().unwrap(), extra[0], extra[1], extra[2], extra[3]]);
    assert_eq!((ce, cc), (re, rc));
    assert_eq!(cc, Some(0));
    // "<out>: X.XX s" — same text modulo the output path, duration within a frame
    let secs = |s: &[u8], p: &Path| {
        let t = String::from_utf8(s.to_vec()).unwrap();
        assert!(t.starts_with(&format!("{}: ", p.display())), "{t}");
        t.trim_end().trim_end_matches(" s").rsplit(": ").next().unwrap().parse::<f64>().unwrap()
    };
    assert!((secs(&cs, &cw) - secs(&rs, &rw)).abs() < 0.05);

    // lynx-xmp documents few-LSB mixer differences (spline LUT / volume ramp), so compare length
    // (within 5%) and waveform correlation, exactly as lynx-xmp's own parity test does
    let (cp, rp) = (wav_data(&std::fs::read(&cw).unwrap()), wav_data(&std::fs::read(&rw).unwrap()));
    assert!(!cp.is_empty() && !rp.is_empty());
    assert!(((cp.len() as f64 - rp.len() as f64).abs() / cp.len() as f64) < 0.05, "len {} vs {}", cp.len(), rp.len());
    assert!(correlation(&cp, &rp) > 0.9);
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&module);
    let _ = std::fs::remove_file(cw);
    let _ = std::fs::remove_file(rw);
}

fn make_fk_state() -> Vec<u8> {
    let mut s = vec![0u8; 28];
    for (i, v) in [0, 0x8000_0000u32 as i32, 3600, 0x2000_0000u32 as i32, 0x2000_0000u32 as i32, 0, 0]
        .iter()
        .enumerate()
    {
        s[4 * i..4 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    s
}

#[test]
fn fruitkickrender_matches_cpp_byte_for_byte() {
    let r = root();
    let Some(cpp) = compile(
        "fruitkickrender",
        vec![
            "-std=c++20".into(), inc(&r, "src"),
            r.join("tools/fruitkickrender.cpp").display().to_string(),
            r.join("build-cpp/liblynx_core.a").display().to_string(),
            "-lpthread".into(),
            "-ldl".into(),
        ],
        "build-cpp/liblynx_core.a",
    ) else {
        eprintln!("skipped: liblynx_core.a not built");
        return;
    };
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_fruitkickrender"));

    // usage and unusable state: byte-exact stderr and exit codes
    let (cs, ce, cc) = run(&cpp, &[]);
    let (rs, re, rc) = run(&rust, &[]);
    assert_eq!((cs, ce, cc), (rs, re, rc));
    let (cs, ce, cc) = run(&cpp, &["/nonexistent/state.bin", "x.f32", "100", "48000"]);
    let (rs, re, rc) = run(&rust, &["/nonexistent/state.bin", "x.f32", "100", "48000"]);
    assert_eq!((cs, ce, cc), (rs, re, rc));

    let state = temp("state.bin");
    std::fs::write(&state, make_fk_state()).unwrap();
    for extra in [
        vec!["note=0,60,1,0,0,-1"],
        vec!["blk=128", "tick=0,1200", "tempo=120", "note=100,60,0.8,0.2,50,2400"],
        vec!["render", "note=0,72,1,0,0,4800"],
        vec!["tempo=120abc", "tick=0,1200x", "note=0,60,1,0,.5e1junk,-1"],
    ] {
        let (co, ro) = (temp("cpp.f32"), temp("rust.f32"));
        let mut ca = vec![state.to_str().unwrap(), co.to_str().unwrap(), "24000", "48000"];
        let mut ra = vec![state.to_str().unwrap(), ro.to_str().unwrap(), "24000", "48000"];
        ca.extend_from_slice(&extra);
        ra.extend_from_slice(&extra);
        let (cs, ce, cc) = run(&cpp, &ca);
        let (rs, re, rc) = run(&rust, &ra);
        assert_eq!((cs, ce, cc), (rs, re, rc), "extra {extra:?}");
        assert_eq!(cc, Some(0));
        assert_eq!(std::fs::read(&co).unwrap(), std::fs::read(&ro).unwrap(), "extra {extra:?}");
        let _ = std::fs::remove_file(&co);
        let _ = std::fs::remove_file(&ro);
    }
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&state);
}

/// The playing state of tests/drumaxxrender.rs (lynx-dsp-f's drumaxx test kit state).
fn make_dx_state() -> Vec<u8> {
    use lynx_dsp_f::drumaxx::set_param;
    const PARAM_COUNT: usize = 720;
    const PAD_COUNT: usize = 16;
    let size = 4 + 0x100 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 0x800 + PAD_COUNT;
    let mut s = Vec::with_capacity(8 + size);
    s.extend_from_slice(b"SSLF");
    s.extend_from_slice(&(size as u32).to_le_bytes());
    s.extend_from_slice(&0x444d5333u32.to_le_bytes());
    let mut n = [0u8; 0x100];
    n[..3].copy_from_slice(b"Kit");
    s.extend_from_slice(&n);
    for i in 0..PARAM_COUNT {
        s.extend_from_slice(&(i as f32).to_le_bytes());
    }
    s.resize(8 + size, 0);
    let set = |s: &mut Vec<u8>, pad: usize, j: i64, v: f32| set_param(s, (44 * pad) as i64 + j, v);
    for pad in 0..PAD_COUNT {
        set(&mut s, pad, 0, 0.0);
        set(&mut s, pad, 4, 0.0);
    }
    for (j, v) in [
        (0, 0.5),
        (1, 0.5),
        (2, 0.0),
        (4, 36.0),
        (7, 0.5),
        (8, 0.5),
        (9, 0.5),
        (11, 0.5),
        (12, 0.5),
        (13, 0.5),
        (14, 0.5),
        (15, 0.5),
        (16, 0.5),
        (17, 0.5),
        (20, 0.5),
        (21, 0.5),
        (22, 0.5),
    ] {
        set(&mut s, 0, j, v);
    }
    set_param(&mut s, 0x2c1, 0.5);
    set_param(&mut s, 0x2c3, 1.0);
    for b in 0..8 {
        set_param(&mut s, 0x2c4 + b, 0.5);
    }
    set_param(&mut s, 0x2cc, 1.0);
    set_param(&mut s, 0x2cd, 0.5);
    set_param(&mut s, 0x2ce, 0.5);
    s
}

#[test]
fn drumaxxrender_matches_cpp_byte_for_byte() {
    let r = root();
    let Some(cpp) = compile(
        "drumaxxrender",
        vec![
            "-std=c++20".into(), inc(&r, "src"),
            r.join("tools/drumaxxrender.cpp").display().to_string(),
            r.join("build-cpp/liblynx_core.a").display().to_string(),
            "-lpthread".into(),
            "-ldl".into(),
        ],
        "build-cpp/liblynx_core.a",
    ) else {
        eprintln!("skipped: liblynx_core.a not built");
        return;
    };
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_drumaxxrender"));

    let (cs, ce, cc) = run(&cpp, &[]);
    let (rs, re, rc) = run(&rust, &[]);
    assert_eq!((cs, ce, cc), (rs, re, rc));
    let (cs, ce, cc) = run(&cpp, &["/nonexistent/state.bin", "x.f32", "100", "48000"]);
    let (rs, re, rc) = run(&rust, &["/nonexistent/state.bin", "x.f32", "100", "48000"]);
    assert_eq!((cs, ce, cc), (rs, re, rc));

    let state = temp("dxstate.bin");
    std::fs::write(&state, make_dx_state()).unwrap();
    for extra in [
        vec!["note=0,36,1,1,0"],
        vec!["blk=128", "note=100,36,1,1,1200"],
        vec!["note=0,36,1,1,.5e1junk"],
    ] {
        let (co, ro) = (temp("cpp.f32"), temp("rust.f32"));
        let mut ca = vec![state.to_str().unwrap(), co.to_str().unwrap(), "4800", "48000"];
        let mut ra = vec![state.to_str().unwrap(), ro.to_str().unwrap(), "4800", "48000"];
        ca.extend_from_slice(&extra);
        ra.extend_from_slice(&extra);
        let (cs, ce, cc) = run(&cpp, &ca);
        let (rs, re, rc) = run(&rust, &ra);
        assert_eq!((cs, ce, cc), (rs, re, rc), "extra {extra:?}");
        assert_eq!(cc, Some(0));
        assert_eq!(std::fs::read(&co).unwrap(), std::fs::read(&ro).unwrap(), "extra {extra:?}");
        let _ = std::fs::remove_file(&co);
        let _ = std::fs::remove_file(&ro);
    }
    let _ = std::fs::remove_file(&cpp);
    let _ = std::fs::remove_file(&state);
}

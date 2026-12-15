// Behaviour and cross-language parity of tools/modrender.cpp (on lynx-xmp).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("modrender-{name}-{}-{}.{}", std::process::id(), next(), name.rsplit('.').next().unwrap_or("out")))
}

/// A small 4-channel ProTracker module (the fixture of lynx-xmp's render tests):
/// one looping square sample, a C-3 note on row 0 and a volume-0 command on row 32.
fn make_mod() -> Vec<u8> {
    let mut b = vec![0u8; 1084];
    b[..9].copy_from_slice(b"test.mod ");
    let h = 20;
    b[h..h + 6].copy_from_slice(b"square");
    b[h + 22..h + 24].copy_from_slice(&64u16.to_be_bytes());
    b[h + 25] = 64;
    b[h + 26..h + 28].copy_from_slice(&0u16.to_be_bytes());
    b[h + 28..h + 30].copy_from_slice(&64u16.to_be_bytes());
    b[950] = 1;
    b[951] = 0;
    b[1080..1084].copy_from_slice(b"M.K.");
    let mut pat = vec![0u8; 64 * 4 * 4];
    let put = |pat: &mut [u8], row: usize, ch: usize, a: u8, bb: u8, c: u8, d: u8| {
        let o = (row * 4 + ch) * 4;
        pat[o] = a;
        pat[o + 1] = bb;
        pat[o + 2] = c;
        pat[o + 3] = d;
    };
    put(&mut pat, 0, 0, 0x01, 0xac, 0x10, 0x00);
    put(&mut pat, 32, 0, 0x00, 0x00, 0x0c, 0x00);
    b.extend_from_slice(&pat);
    for i in 0..128 {
        b.push(if (i / 16) % 2 == 0 { 80u8 } else { 0u8.wrapping_sub(80) });
    }
    b
}

fn mod_file() -> PathBuf {
    let p = tmp("fixture.mod");
    std::fs::write(&p, make_mod()).unwrap();
    p
}

fn wav_pcm(bytes: &[u8]) -> Vec<i16> {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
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

fn rms(x: &[i16]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64).sqrt()
}

fn correlation(a: &[i16], b: &[i16]) -> f64 {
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

fn cpp_oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MODRENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let lib = root.join("build-cpp/liblibxmp_lite.a");
    let tool = root.join("tools/modrender.cpp");
    let inc = root.join("third_party/libxmp-lite/include/libxmp-lite");
    if !lib.exists() || !tool.exists() {
        return None;
    }
    let out = tmp("oracle");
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

#[test]
fn renders_a_wav_once_and_deterministically() {
    let bin = env!("CARGO_BIN_EXE_modrender");
    let m = mod_file();
    let out_path = tmp("rust.wav");
    let run = |out: &Path| {
        Command::new(bin)
            .args([m.to_str().unwrap(), out.to_str().unwrap(), "--rate", "44100", "--interp", "linear"])
            .output()
            .unwrap()
    };
    let r = run(&out_path);
    assert_eq!(r.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&r.stderr));
    let stdout = String::from_utf8_lossy(&r.stdout).into_owned();
    let bytes = std::fs::read(&out_path).unwrap();
    // header: 16-bit stereo at the requested rate
    assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 44100);
    assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 16);
    let pcm = wav_pcm(&bytes);
    assert!(rms(&pcm) > 100.0, "rms {}", rms(&pcm));
    assert_eq!(stdout, format!("{}: {:.2} s\n", out_path.display(), pcm.len() as f64 / 2.0 / 44100.0));
    // second run byte-identical
    let out2 = tmp("rust2.wav");
    assert_eq!(run(&out2).status.code(), Some(0));
    assert_eq!(std::fs::read(&out2).unwrap(), bytes);
    for p in [&m, &out_path, &out2] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn usage_and_load_failures_match_the_cpp_tool() {
    let bin = env!("CARGO_BIN_EXE_modrender");
    let out = Command::new(bin).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "usage: modrender <module> <out.wav> [--rate N] [--mix 0..100] [--interp nearest|linear|spline]\n"
    );

    let missing = tmp("missing.mod");
    let out = Command::new(bin).args([missing.to_str().unwrap(), "/tmp/x.wav"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), format!("cannot load {}\n", missing.display()));

    let junk = tmp("junk.mod");
    std::fs::write(&junk, b"not a module").unwrap();
    let out = Command::new(bin).args([junk.to_str().unwrap(), "/tmp/x.wav"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), format!("cannot load {}\n", junk.display()));

    // a rate libxmp refuses fails startup silently, like the C++ tool
    let m = mod_file();
    let out = Command::new(bin)
        .args([m.to_str().unwrap(), "/tmp/x.wav", "--rate", "10"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let _ = std::fs::remove_file(junk);
    let _ = std::fs::remove_file(m);
}

#[test]
fn matches_the_cpp_modrender() {
    let Some(cpp) = cpp_oracle() else {
        eprintln!("skipped: build-cpp/liblibxmp_lite.a not built (see PORTING.md)");
        return;
    };
    let m = mod_file();
    let a = tmp("cpp.wav");
    let b = tmp("rust.wav");
    let args = ["--rate", "44100", "--interp", "linear"];
    for (bin, out) in [(cpp.as_path(), &a), (Path::new(env!("CARGO_BIN_EXE_modrender")), &b)] {
        let st = Command::new(bin).arg(&m).arg(out).args(args).output().unwrap();
        assert_eq!(st.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&st.stderr));
    }
    let pcm_c = wav_pcm(&std::fs::read(&a).unwrap());
    let pcm_r = wav_pcm(&std::fs::read(&b).unwrap());
    let (lc, lr) = (pcm_c.len(), pcm_r.len());
    assert!(((lr as f64 - lc as f64).abs() / lc.max(1) as f64) < 0.05, "length rust {lr} vs cpp {lc}");
    let corr = correlation(&pcm_r, &pcm_c);
    assert!(corr > 0.9, "correlation {corr}");
    for p in [&m, &a, &b, &cpp] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn flag_parsing_edge_cases_match_the_cpp_tool() {
    let bin = env!("CARGO_BIN_EXE_modrender");
    let m = mod_file();
    let run = |tag: &str, extra: &[&str]| {
        let out_path = tmp(&format!("{tag}.wav"));
        let r = Command::new(bin)
            .args([m.to_str().unwrap(), out_path.to_str().unwrap()])
            .args(extra)
            .output()
            .unwrap();
        let bytes = std::fs::read(&out_path).unwrap_or_default();
        let _ = std::fs::remove_file(&out_path);
        (r, bytes)
    };
    // atoi takes the numeric prefix
    let (r, plain) = run("plain", &["--rate", "44100"]);
    assert_eq!(r.status.code(), Some(0));
    let (r, prefixed) = run("prefixed", &["--rate", "44100junk"]);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(prefixed, plain);

    // a trailing flag without a value is never read (pairs only)
    let (r, unpaired) = run("unpaired", &["--rate"]);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(unpaired, plain);

    // unknown flag pairs are consumed pairwise and ignored
    let (r, unknown) = run("unknown", &["--bogus", "x"]);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(unknown, plain);

    // any interp other than nearest/linear is spline, like the C++ ternary
    let (r, bogus_interp) = run("bogusinterp", &["--interp", "bogus"]);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(bogus_interp, plain);

    // huge rate digits saturate instead of overflowing/panicking; startup fails
    let r = Command::new(bin)
        .args([m.to_str().unwrap(), "/tmp/x.wav", "--rate", "99999999999999999999999999"])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1), "must not panic (101): {}", String::from_utf8_lossy(&r.stderr));

    // unwritable output: fopen fails in C++ after the render -> exit 1, no stdout line
    let r = Command::new(bin)
        .args([m.to_str().unwrap(), "/nonexistent-dir-lynx/x.wav"])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert!(r.stdout.is_empty());
    let _ = std::fs::remove_file(m);
}

#[test]
fn wrapping_rate_matches_wrapped_rate() {
    // C atoi is (int)strtol: --rate 4295011396 (= 2^32 + 44100) wraps to 44100,
    // not the i32-saturated 2147483647, so both spellings write the same WAV.
    let bin = env!("CARGO_BIN_EXE_modrender");
    let m = mod_file();
    let run = |out: &Path, rate: &str| -> i32 {
        Command::new(bin)
            .args([m.to_str().unwrap(), out.to_str().unwrap(), "--rate", rate, "--interp", "linear"])
            .output()
            .unwrap()
            .status
            .code()
            .unwrap_or(-1)
    };
    let (a, b) = (tmp("wrap.wav"), tmp("rate.wav"));
    assert_eq!(run(&a, "4295011396"), 0);
    assert_eq!(run(&b, "44100"), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    for p in [&m, &a, &b] {
        let _ = std::fs::remove_file(p);
    }
}

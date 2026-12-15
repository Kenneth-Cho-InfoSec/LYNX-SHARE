// Behaviour and cross-language parity of tools/lynxtunelab.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LYNXTUNELAB_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/lynxtunelab");
    p.exists().then_some(p)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lynxtunelab-{name}-{}-{}.wav", std::process::id(), next()))
}

/// A 16-bit mono WAV of a harmonic tone gliding nowhere: `hz` for `secs`.
fn tone_wav(hz: f64, secs: f64) -> Vec<u8> {
    let sr = 44100u32;
    let n = (sr as f64 * secs) as usize;
    let mut data: Vec<u8> = Vec::with_capacity(44 + n * 2);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&((36 + n * 2) as u32).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&sr.to_le_bytes());
    data.extend_from_slice(&(sr * 2).to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&((n * 2) as u32).to_le_bytes());
    let mut ph = 0.0f64;
    for _ in 0..n {
        ph += hz / sr as f64;
        ph -= ph.floor();
        let mut v = 0.0f64;
        for k in 1..=20 {
            v += (2.0 * std::f64::consts::PI * k as f64 * ph).sin() / k as f64;
        }
        let s = (0.25 * v).clamp(-1.0, 1.0);
        data.extend_from_slice(&((s * 32767.0) as i16).to_le_bytes());
    }
    data
}

fn read_f32_wav(path: &Path) -> Vec<f32> {
    let d = std::fs::read(path).unwrap();
    assert_eq!(&d[0..4], b"RIFF");
    let n = u32::from_le_bytes(d[40..44].try_into().unwrap()) as usize;
    d[44..44 + n]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn run_lab(bin: &Path, input: &Path, out: &str, args: &[&str]) -> (i32, String) {
    let mut cmd = Command::new(bin);
    cmd.arg(input).arg(out);
    cmd.args(args);
    let o = cmd.output().unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

#[test]
fn usage_cannot_read_and_unknown_option_exit_codes() {
    let bin = Path::new(env!("CARGO_BIN_EXE_lynxtunelab"));
    // argc < 3: usage, exit 1 (the C++ tool's code, unlike the render tools' 2)
    let o = Command::new(bin).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    // unreadable input: exit 2
    let missing = tmp("missing");
    let (code, _) = run_lab(bin, &missing, "-", &[]);
    assert_eq!(code, 2);
    // unknown option: exit 1; a bare word without '=' is silently skipped
    let inp = tmp("in");
    std::fs::write(&inp, tone_wav(220.0, 0.2)).unwrap();
    let (code, _) = run_lab(bin, &inp, "-", &["frobnicate=1"]);
    assert_eq!(code, 1);
    let (code, _) = run_lab(bin, &inp, "-", &["frobnicate"]);
    assert_eq!(code, 0);
    let _ = std::fs::remove_file(inp);
}

#[test]
fn renders_a_corrected_wav_with_the_cpp_latency() {
    let bin = Path::new(env!("CARGO_BIN_EXE_lynxtunelab"));
    // A3 + 40 cents
    let inp = tmp("in");
    std::fs::write(&inp, tone_wav(220.0 * 2f64.powf(40.0 / 1200.0), 1.0)).unwrap();
    let outp = tmp("out");
    let trace = tmp("trace").with_extension("csv");
    let (code, stdout) = run_lab(
        bin,
        &inp,
        outp.to_str().unwrap(),
        &["retune=0", &format!("trace={}", trace.to_str().unwrap())],
    );
    assert_eq!(code, 0, "{stdout}");
    // Alto / Tenor range, normal latency at 44100: ceil(2 * 44100 / 80) + 4
    let want_lat = (2.0f64 * 44100.0 / 80.0).ceil() as i32 + 4;
    assert!(
        stdout.contains(&format!("\"latency\": {want_lat}")),
        "{stdout}"
    );
    assert!(stdout.contains("\"samples\": 44100"), "{stdout}");
    let y = read_f32_wav(&outp);
    assert_eq!(y.len(), 44100);
    assert!(y.iter().all(|v| v.is_finite()));
    assert!(y.iter().skip(20000).any(|v| v.abs() > 0.05));
    // the trace's last block: sung ≈ A3+40c (57.4), target A3 (57)
    let csv = std::fs::read_to_string(&trace).unwrap();
    let last = csv.lines().last().unwrap();
    let f: Vec<f64> = last.split(',').filter_map(|s| s.parse().ok()).collect();
    assert_eq!(f.len(), 4, "{last}");
    assert!((f[1] - 57.4).abs() < 0.5, "sung {} in {last}", f[1]);
    assert_eq!(f[2], 57.0, "target in {last}");
    assert!((f[3] + 0.4).abs() < 0.15, "shift {} in {last}", f[3]);
    for p in [inp, outp, trace] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn silence_in_is_silence_out_and_output_is_deterministic() {
    let bin = Path::new(env!("CARGO_BIN_EXE_lynxtunelab"));
    let inp = tmp("silence");
    std::fs::write(&inp, tone_wav(0.0, 0.25)).unwrap(); // hz 0: every sample 0 after quantisation? no: sin(0)=0
    // tone_wav(0) is a zero signal (phase never advances, sin(0)=0)
    let a = tmp("a");
    let b = tmp("b");
    for outp in [&a, &b] {
        let (code, _) = run_lab(bin, &inp, outp.to_str().unwrap(), &["retune=20"]);
        assert_eq!(code, 0);
    }
    let ya = read_f32_wav(&a);
    assert!(ya.iter().all(|v| *v == 0.0));
    assert_eq!(ya, read_f32_wav(&b));
    for p in [inp, a, b] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn matches_the_cpp_oracle() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/lynxtunelab not built (see PORTING.md)");
        return;
    };
    let inp = tmp("oracle-in");
    std::fs::write(&inp, tone_wav(220.0 * 2f64.powf(40.0 / 1200.0), 1.0)).unwrap();
    let cpp_out = tmp("oracle-cpp");
    let rust_out = tmp("oracle-rust");
    let args = ["retune=20", "p49=0.25"];
    let (c1, s1) = run_lab(&cpp, &inp, cpp_out.to_str().unwrap(), &args);
    let (c2, s2) = run_lab(
        Path::new(env!("CARGO_BIN_EXE_lynxtunelab")),
        &inp,
        rust_out.to_str().unwrap(),
        &args,
    );
    assert_eq!((c1, c2), (0, 0), "{s1} / {s2}");
    let (y1, y2) = (read_f32_wav(&cpp_out), read_f32_wav(&rust_out));
    assert_eq!(y1.len(), y2.len());
    let max_diff = y1
        .iter()
        .zip(&y2)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    // the Rust engine mirrors the C++ operation order (detector + PSOLA in f32/f64
    // as there), so the outputs agree to float rounding, not merely musically
    assert!(max_diff < 1e-5, "max sample difference {max_diff}");
    for p in [inp, cpp_out, rust_out] {
        let _ = std::fs::remove_file(p);
    }
}

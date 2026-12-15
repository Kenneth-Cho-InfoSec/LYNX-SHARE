// Behaviour and cross-language parity of tools/dx10render.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("DX10RENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/dx10render");
    p.exists().then_some(p)
}

fn state() -> Vec<u8> {
    let params: [i32; 22] = [
        30000, 20000, 15000, 25000, 35000, 40000, 12000, 22000, 32000, 42000, 10000, 26000, 36000, 46000, 18000, 28000,
        38000, 48000, 8000, 20000, 30000, 1,
    ];
    let mut d = 1i32.to_le_bytes().to_vec();
    for p in params {
        d.extend_from_slice(&p.to_le_bytes());
    }
    d
}

const ARGS: [&str; 8] = [
    "512",
    "44100",
    "blk=512",
    "maxpoly=4",
    "tick=96",
    "ppq=96",
    "tempo=140",
    "note=0,60,0.8,0.7,0,0,-1",
];

fn state_file() -> PathBuf {
    let p = std::env::temp_dir().join(format!("dx10-state-{}-{}.bin", std::process::id(), next()));
    std::fs::write(&p, state()).unwrap();
    p
}

fn run(bin: &Path, state: &Path, out: &Path, args: &[&str]) -> i32 {
    let mut all = vec![state.to_str().unwrap(), out.to_str().unwrap()];
    all.extend_from_slice(args);
    Command::new(bin).args(&all).output().unwrap().status.code().unwrap_or(-1)
}

#[test]
fn renders_the_reference_output() {
    let state = state_file();
    let out = std::env::temp_dir().join(format!("dx10-rust-{}.f32", std::process::id()));
    let code = run(Path::new(env!("CARGO_BIN_EXE_dx10render")), &state, &out, &ARGS);
    assert_eq!(code, 0);
    let got = std::fs::read(&out).unwrap();
    assert_eq!(got.len(), 512 * 2 * 4);
    // the C++ reference model's first samples (tools/dx10render.cpp on this state)
    let golden: [u32; 8] = [0x37cd208d, 0x37cd208d, 0x397e91b4, 0x397e91b4, 0x3a4de182, 0x3a4de182, 0x3ad1ae60, 0x3ad1ae60];
    for (i, want) in golden.iter().enumerate() {
        let got = u32::from_le_bytes(got[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(got, *want, "sample {i}");
    }
    let _ = std::fs::remove_file(out);
    let _ = std::fs::remove_file(state);
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let out = Command::new(env!("CARGO_BIN_EXE_dx10render")).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = std::env::temp_dir().join(format!("dx10-bad-{}.bin", std::process::id()));
    std::fs::write(&bad, 3i32.to_le_bytes()).unwrap();
    let dst = std::env::temp_dir().join(format!("dx10-bad-{}.f32", std::process::id()));
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_dx10render")), &bad, &dst, &["64", "44100"]), 1);
    let _ = std::fs::remove_file(bad);
}

#[test]
fn deterministic_and_event_splitting() {
    let state = state_file();
    let a = std::env::temp_dir().join(format!("dx10-a-{}.f32", std::process::id()));
    let b = std::env::temp_dir().join(format!("dx10-b-{}.f32", std::process::id()));
    let args = [
        "1000",
        "44100",
        "blk=7",
        "tick=11",
        "note=0,60,0.9,0.9,0.2,0,-1",
        "note=100,64,0.1,0.1,0.2,0,50",
    ];
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_dx10render")), &state, &a, &args), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_dx10render")), &state, &b, &args), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    for p in [a, b, state] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn matches_the_cpp_oracle() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/dx10render not built (see PORTING.md)");
        return;
    };
    let state = state_file();
    let cpp_out = std::env::temp_dir().join(format!("dx10-cpp-{}.f32", std::process::id()));
    let rust_out = std::env::temp_dir().join(format!("dx10-rust-parity-{}.f32", std::process::id()));
    let args = [
        "3000",
        "48000",
        "blk=100",
        "maxpoly=2",
        "tick=37",
        "ppq=96",
        "tempo=120",
        "note=10,48,0.4,0.5,-0.8,300,-1",
        "note=-20,36,0.7,0.7,0.0,0,-1",
        "note=200,60,1.0,1.0,0.0,0,900",
    ];
    assert_eq!(run(&cpp, &state, &cpp_out, &args), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_dx10render")), &state, &rust_out, &args), 0);
    assert_eq!(std::fs::read(&rust_out).unwrap(), std::fs::read(&cpp_out).unwrap());
    for p in [cpp_out, rust_out, state] {
        let _ = std::fs::remove_file(p);
    }
}

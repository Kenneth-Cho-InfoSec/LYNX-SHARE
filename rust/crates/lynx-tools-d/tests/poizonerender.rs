// Behaviour and cross-language parity of tools/poizonerender.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_dsp_b::poi_zone::{RefNote, default_state, render_reference};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("POIZONERENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/poizonerender");
    p.exists().then_some(p)
}

fn state_file() -> PathBuf {
    let p = std::env::temp_dir().join(format!("poizone-state-{}-{}.bin", std::process::id(), next()));
    std::fs::write(&p, default_state()).unwrap();
    p
}

const ARGS: [&str; 5] = ["2048", "44100", "blk=256", "bpm=120", "note=0,60,0.8,1.0,0.0,0.0"];

fn run(bin: &Path, state: &Path, out: &Path) -> i32 {
    let mut args = vec![state.to_str().unwrap(), out.to_str().unwrap()];
    args.extend(ARGS);
    Command::new(bin).args(&args).output().unwrap().status.code().unwrap_or(-1)
}

#[test]
fn renders_the_reference_output() {
    let state = state_file();
    let out = std::env::temp_dir().join(format!("poizone-rust-{}.f32", std::process::id()));
    let code = run(Path::new(env!("CARGO_BIN_EXE_poizonerender")), &state, &out);
    assert_eq!(code, 0);

    let notes = [RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }];
    let expected = render_reference(&default_state(), &notes, 44100.0, 2048, 256, 120.0, 0, false);
    let got = std::fs::read(&out).unwrap();
    assert_eq!(got.len(), expected.len() * 4);
    for (i, e) in expected.iter().enumerate() {
        let g = f32::from_le_bytes(got[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(g.to_bits(), e.to_bits(), "sample {i}");
    }
    let _ = std::fs::remove_file(out);
    let _ = std::fs::remove_file(state);
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let bin = env!("CARGO_BIN_EXE_poizonerender");
    let out = Command::new(bin).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = std::env::temp_dir().join(format!("poizone-bad-{}.bin", std::process::id()));
    std::fs::write(&bad, b"nope").unwrap();
    let out = Command::new(bin).args([bad.to_str().unwrap(), "/tmp/x.f32", "16", "44100"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");
    let _ = std::fs::remove_file(bad);
}

#[test]
fn matches_the_cpp_poizonerender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/poizonerender not built (see PORTING.md)");
        return;
    };
    let state = state_file();
    let a = std::env::temp_dir().join(format!("poizone-cpp-{}.f32", std::process::id()));
    let b = std::env::temp_dir().join(format!("poizone-rust2-{}.f32", std::process::id()));
    assert_eq!(run(&cpp, &state, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_poizonerender")), &state, &b), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    let _ = std::fs::remove_file(a);
    let _ = std::fs::remove_file(b);
    let _ = std::fs::remove_file(state);
}

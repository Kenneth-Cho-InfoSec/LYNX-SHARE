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

#[test]
fn atoi_atof_prefix_args_match_the_cpp_tool() {
    // C atoi("2048junk") and atof(" 44100junk") take the numeric prefix.
    let bin = Path::new(env!("CARGO_BIN_EXE_poizonerender"));
    let state = state_file();
    let out = std::env::temp_dir().join(format!("poizone-prefix-{}.f32", std::process::id()));
    let got = Command::new(bin)
        .args([state.to_str().unwrap(), out.to_str().unwrap(), "2048junk", " 44100junk", "blk=256", "note=0,60,0.8,1.0,0.0,0.0"])
        .status()
        .unwrap()
        .code();
    assert_eq!(got, Some(0));
    let notes = [RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }];
    let expected = render_reference(&default_state(), &notes, 44100.0, 2048, 256, 120.0, 0, false);
    let mut want = Vec::with_capacity(expected.len() * 4);
    for s in &expected {
        want.extend_from_slice(&s.to_le_bytes());
    }
    assert_eq!(std::fs::read(&out).unwrap(), want);
    let _ = std::fs::remove_file(out);
    let _ = std::fs::remove_file(state);
}

#[test]
fn malformed_notes_are_dropped_like_sscanf() {
    let bin = Path::new(env!("CARGO_BIN_EXE_poizonerender"));
    let state = state_file();
    let run = |tag: &str, note: &str| {
        let out = std::env::temp_dir().join(format!("poizone-{tag}-{}.f32", std::process::id()));
        let st = Command::new(bin)
            .args([state.to_str().unwrap(), out.to_str().unwrap(), "2048", "44100", "blk=256", note])
            .status()
            .unwrap()
            .code();
        assert_eq!(st, Some(0), "{tag}");
        let bytes = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(out);
        bytes
    };
    let silent = run("none", "note=0,60,0.8");
    // junk after a field stops sscanf before six conversions: note dropped
    assert_eq!(run("junk", "note=0,60,0.8junk,1.0,0.0,0.0"), silent, "junk-field note must be dropped");
    assert_eq!(run("five", "note=0,60,0.8,1.0,0.0"), silent, "five-field note must be dropped");
    // sscanf conversions skip leading whitespace: spaced note sounds
    let spaced = run("spaced", "note=0, 60, 0.8, 1.0, 0.0, 0.0");
    assert_ne!(spaced, silent, "spaced note must be taken");
    assert_eq!(spaced, run("plain", "note=0,60,0.8,1.0,0.0,0.0"));
    let _ = std::fs::remove_file(state);
}

#[test]
fn missing_truncated_state_and_zero_length_exit_1() {
    let bin = env!("CARGO_BIN_EXE_poizonerender");
    let missing = std::env::temp_dir().join(format!("poizone-missing-{}.bin", std::process::id()));
    let out = Command::new(bin).args([missing.to_str().unwrap(), "/tmp/x.f32", "16", "44100"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");

    // a truncated state whose header survives still renders (the engine
    // reads the missing tail as zero); it must not panic
    let full = default_state();
    let trunc = std::env::temp_dir().join(format!("poizone-trunc-{}.bin", std::process::id()));
    let trunc_out = std::env::temp_dir().join(format!("poizone-trunc-out-{}.f32", std::process::id()));
    std::fs::write(&trunc, &full[..full.len() / 2]).unwrap();
    let out = Command::new(bin)
        .args([trunc.to_str().unwrap(), trunc_out.to_str().unwrap(), "16", "44100"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(&trunc_out).unwrap().len(), 16 * 2 * 4);
    let _ = std::fs::remove_file(&trunc);
    let _ = std::fs::remove_file(&trunc_out);

    let state = state_file();
    let out = Command::new(bin).args([state.to_str().unwrap(), "/tmp/x.f32", "0", "44100"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "zero length renders empty, like the C++ tool");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");

    // unwritable output path: fopen fails in C++ -> exit 1
    let out = Command::new(bin)
        .args([state.to_str().unwrap(), "/nonexistent-dir-lynx/x.f32", "16", "44100"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let _ = std::fs::remove_file(state);
}

#[test]
fn hex_float_and_wrapping_int_args_match_decimal() {
    // C strtod/strtol semantics: hex floats parse (0x1.8p-1 == 0.75,
    // 0xac44 == 44100) and int overflow wraps modulo 2^32 (blk=4294967552
    // is blk=256), exactly as the C++ tool's sscanf/atoi/atof behave.
    let bin = Path::new(env!("CARGO_BIN_EXE_poizonerender"));
    let state = state_file();
    let tmp = |tag: &str| std::env::temp_dir().join(format!("poizone-{tag}-{}-{}.f32", std::process::id(), next()));
    let run = |out: &Path, extra: &[&str]| -> i32 {
        let mut args = vec![state.to_str().unwrap(), out.to_str().unwrap(), "2048"];
        args.extend(extra);
        Command::new(bin).args(&args).output().unwrap().status.code().unwrap_or(-1)
    };
    let (a, b, c, d, e) = (tmp("hex"), tmp("dec"), tmp("hexrate"), tmp("wrap"), tmp("blk"));
    let note_dec = "note=0,60,0.75,1.0,0.0,0.0";
    assert_eq!(run(&a, &["44100", "note=0,60,0x1.8p-1,1.0,0.0,0.0"]), 0);
    assert_eq!(run(&b, &["44100", note_dec]), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap(), "hex float note");
    assert_eq!(run(&c, &["0xac44", note_dec]), 0);
    assert_eq!(std::fs::read(&c).unwrap(), std::fs::read(&b).unwrap(), "hex float rate");
    assert_eq!(run(&d, &["44100", "blk=4294967552", note_dec]), 0);
    assert_eq!(run(&e, &["44100", "blk=256", note_dec]), 0);
    assert_eq!(std::fs::read(&d).unwrap(), std::fs::read(&e).unwrap(), "wrapping blk");
    for p in [a, b, c, d, e, state] {
        let _ = std::fs::remove_file(p);
    }
}

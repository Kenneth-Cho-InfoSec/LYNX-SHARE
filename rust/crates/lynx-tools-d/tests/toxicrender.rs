// Behaviour and cross-language parity of tools/toxicrender.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_dsp_b::toxic::{RefNote, default_state, render_reference};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("toxicrender-{name}-{}-{}.{}", std::process::id(), next(), name.rsplit('.').next().unwrap_or("out")))
}

fn state_file() -> PathBuf {
    let p = tmp("state.bin");
    std::fs::write(&p, default_state()).unwrap();
    p
}

const ARGS: [&str; 4] = ["4096", "44100", "", "note=0,60,0.8,1.0,0.0,0.0"];

fn run(bin: &Path, state: &Path, out: &Path) -> i32 {
    let mut args = vec![state.to_str().unwrap(), out.to_str().unwrap()];
    args.extend(ARGS);
    Command::new(bin).args(&args).output().unwrap().status.code().unwrap_or(-1)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("TOXICRENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/toxicrender");
    p.exists().then_some(p)
}

#[test]
fn renders_the_reference_output() {
    let state = state_file();
    let out = tmp("rust.f32");
    let code = run(Path::new(env!("CARGO_BIN_EXE_toxicrender")), &state, &out);
    assert_eq!(code, 0);

    let notes = [RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }];
    let expected = render_reference(&default_state(), &notes, 44100.0, 4096, "", 512, 125.0, 0, true);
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
    let bin = env!("CARGO_BIN_EXE_toxicrender");
    let out = Command::new(bin).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = tmp("bad.bin");
    std::fs::write(&bad, b"nope").unwrap();
    let out = Command::new(bin).args([bad.to_str().unwrap(), "/tmp/x.f32", "16", "44100", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable (or its waves need the DLL)\n");
    let _ = std::fs::remove_file(bad);
}

#[test]
fn matches_the_cpp_toxicrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/toxicrender not built (see PORTING.md)");
        return;
    };
    let state = state_file();
    let a = tmp("cpp.f32");
    let b = tmp("rust.f32");
    assert_eq!(run(&cpp, &state, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_toxicrender")), &state, &b), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    let _ = std::fs::remove_file(a);
    let _ = std::fs::remove_file(b);
    let _ = std::fs::remove_file(state);
}

#[test]
fn malformed_notes_and_bad_paths_match_the_cpp_tool() {
    let bin = Path::new(env!("CARGO_BIN_EXE_toxicrender"));
    let state = state_file();
    let run = |tag: &str, note: &str| {
        let out = tmp(&format!("{tag}.f32"));
        let st = Command::new(bin)
            .args([state.to_str().unwrap(), out.to_str().unwrap(), "4096", "44100", "", note])
            .status()
            .unwrap()
            .code();
        assert_eq!(st, Some(0), "{tag}");
        let bytes = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(out);
        bytes
    };
    let silent = run("none", "note=0,60,0.8");
    assert_eq!(run("junk", "note=0,60junk,0.8,1.0,0.0,0.0"), silent, "sscanf stops at junk: note dropped");
    let spaced = run("spaced", "note=0, 60, 0.8, 1.0, 0.0, 0.0");
    assert_eq!(spaced, run("plain", "note=0,60,0.8,1.0,0.0,0.0"));

    // missing state file -> empty state -> not usable
    let out = Command::new(bin).args(["/nonexistent-dir-lynx/nope.bin", "/tmp/x.f32", "16", "44100", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable (or its waves need the DLL)\n");

    // unwritable output -> exit 1
    let out = Command::new(bin)
        .args([state.to_str().unwrap(), "/nonexistent-dir-lynx/x.f32", "16", "44100", ""])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let _ = std::fs::remove_file(state);
}

#[test]
fn hex_float_note_matches_decimal() {
    // C strtod: 0x1.8p-1 is an initVol of 0.75, as sscanf("%lf") parses it.
    let bin = Path::new(env!("CARGO_BIN_EXE_toxicrender"));
    let state = state_file();
    let run = |out: &Path, note: &str| -> i32 {
        Command::new(bin)
            .args([state.to_str().unwrap(), out.to_str().unwrap(), "4096", "44100", "", note])
            .output()
            .unwrap()
            .status
            .code()
            .unwrap_or(-1)
    };
    let (a, b) = (tmp("hex.f32"), tmp("dec.f32"));
    assert_eq!(run(&a, "note=0,60,0x1.8p-1,1.0,0.0,0.0"), 0);
    assert_eq!(run(&b, "note=0,60,0.75,1.0,0.0,0.0"), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    assert_eq!(std::fs::read(&a).unwrap().len(), 4096 * 2 * 4);
    for p in [a, b, state] {
        let _ = std::fs::remove_file(p);
    }
}

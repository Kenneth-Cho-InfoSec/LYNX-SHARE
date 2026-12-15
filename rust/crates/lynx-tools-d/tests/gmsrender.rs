// Behaviour and cross-language parity of tools/gmsrender.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_editors::gms::{PARAM_COUNT, RefNote, render_reference};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("gmsrender-{name}-{}-{}.{}", std::process::id(), next(), name.rsplit('.').next().unwrap_or("out")))
}

/// tests.cpp gmsTestState(): "Syn4", NoWave paths, the documented parameter set.
fn test_state() -> Vec<u8> {
    let mut p = [0.0f32; PARAM_COUNT];
    for &i in &[1usize, 2, 44, 55, 56, 57, 58, 59, 60, 207, 208, 209, 210, 211] {
        p[i] = 0.5;
    }
    p[0] = 0.75;
    p[4] = 0.1;
    p[5] = 0.4;
    p[6] = 0.6;
    p[7] = 0.3;
    p[8] = 0.8;
    p[10] = 0.2;
    p[11] = 1.0;
    p[12] = 0.45;
    p[13] = 0.55;
    p[16] = 0.6;
    p[20] = 0.2;
    p[22] = 0.5;
    p[28] = 0.5;
    p[34] = 0.4;
    p[41] = 0.2;
    p[42] = 0.6;
    p[43] = 0.5;
    p[45] = 0.8;
    p[199] = 1.0;
    p[198] = 0.8;
    p[200] = 1.0;
    p[147] = 1.0;
    p[117] = 0.3;
    p[127] = 0.6;
    p[153] = 1.0;
    p[123] = 0.5;
    p[133] = 0.4;
    p[143] = 0.4;
    p[154] = 1.0;
    p[124] = 0.6;
    p[134] = 0.5;
    p[206] = 1.0;
    p[207] = 0.7;
    p[211] = 0.3;
    let mut preset = Vec::new();
    preset.extend_from_slice(b"4nyS");
    for path in ["NoSuchDir\\NoWave A.wav", "NoSuchDir\\NoWave B.wav", "NoSuchDir\\NoWave C.wav", "", "", "", ""] {
        preset.extend_from_slice(path.as_bytes());
        preset.resize(preset.len() + (512 - path.len()), 0);
    }
    preset.extend_from_slice(&0i32.to_le_bytes());
    preset.extend_from_slice(&0i32.to_le_bytes());
    preset.extend_from_slice(&0i32.to_le_bytes());
    for v in p {
        preset.extend_from_slice(&v.to_le_bytes());
    }
    preset.extend_from_slice(b"LYNX test");
    preset.resize(preset.len() + (512 - 9), 0);
    let mut s = Vec::new();
    s.extend_from_slice(b"SSLF");
    s.extend_from_slice(&(preset.len() as u32).to_le_bytes());
    s.extend_from_slice(&preset);
    s
}

fn state_file() -> PathBuf {
    let p = tmp("state.bin");
    std::fs::write(&p, test_state()).unwrap();
    p
}

const ARGS: [&str; 8] = ["2048", "44100", "", "blk=256", "bpm=120", "maxpoly=4", "songpos=2.0", "nofx"];

fn note_args() -> Vec<&'static str> {
    vec!["note=0,60,0.5,1.0,0.0,0.0,1024", "note=512,64,0.4,0.5,-0.2,100.0"]
}

fn run(bin: &Path, state: &Path, out: &Path) -> i32 {
    let mut args = vec![state.to_str().unwrap(), out.to_str().unwrap()];
    args.extend(ARGS);
    let notes = note_args();
    args.extend(notes);
    Command::new(bin).args(&args).output().unwrap().status.code().unwrap_or(-1)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("GMSRENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/gmsrender");
    p.exists().then_some(p)
}

fn expected() -> Vec<f32> {
    let notes = [
        RefNote { start: 0, key: 60, init_vol: 0.5, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 1024 },
        RefNote { start: 512, key: 64, init_vol: 0.4, final_vol: 0.5, final_pan: -0.2, pitch_cents: 100.0, release: -1 },
    ];
    render_reference(&test_state(), &notes, 44100.0, 2048, "", 256, 120.0, 4, 2.0, false)
}

#[test]
fn renders_the_reference_output() {
    let state = state_file();
    let out = tmp("rust.f32");
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_gmsrender")), &state, &out), 0);

    let expected = expected();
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
fn nofx_runs_the_voices_only() {
    // the C++ tool's [nofx] option reaches renderReference's effects flag.
    let state = state_file();
    let bin = Path::new(env!("CARGO_BIN_EXE_gmsrender"));
    let fx = tmp("fx.f32");
    let dry = tmp("dry.f32");
    let base = vec![state.to_str().unwrap(), fx.to_str().unwrap(), "2048", "44100", "", "note=0,60,0.5,1.0,0.0,0.0,1024"];
    assert_eq!(Command::new(bin).args(&base).status().unwrap().code(), Some(0));
    let mut dry_args = base;
    dry_args[1] = dry.to_str().unwrap();
    dry_args.push("nofx");
    assert_eq!(Command::new(bin).args(dry_args).status().unwrap().code(), Some(0));
    assert_ne!(std::fs::read(&fx).unwrap(), std::fs::read(&dry).unwrap());
    for p in [fx, dry, state] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let bin = env!("CARGO_BIN_EXE_gmsrender");
    let out = Command::new(bin).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = tmp("bad.bin");
    std::fs::write(&bad, b"nope").unwrap();
    let out = Command::new(bin).args([bad.to_str().unwrap(), "/tmp/x.f32", "16", "44100", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");
    let _ = std::fs::remove_file(bad);
}

#[test]
fn matches_the_cpp_gmsrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/gmsrender not built (see PORTING.md)");
        return;
    };
    let state = state_file();
    let a = tmp("cpp.f32");
    let b = tmp("rust2.f32");
    assert_eq!(run(&cpp, &state, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_gmsrender")), &state, &b), 0);
    let ca = std::fs::read(&a).unwrap();
    let rb = std::fs::read(&b).unwrap();
    assert_eq!(ca.len(), rb.len());
    let mut peak = 0.0f32;
    let mut worst = 0.0f32;
    for (x, y) in ca.chunks_exact(4).zip(rb.chunks_exact(4)) {
        let x = f32::from_le_bytes(x.try_into().unwrap());
        let y = f32::from_le_bytes(y.try_into().unwrap());
        peak = peak.max(x.abs());
        worst = worst.max((x - y).abs());
    }
    // the Rust engine is f32 like the C++ one but not bit-exact (its own golden test allows 1e-6 RMS)
    assert!(peak > 1e-3, "silent render: peak {peak}");
    assert!(worst < 1e-6, "max difference {worst}");
    for p in [a, b, state] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn malformed_notes_and_bad_paths_match_the_cpp_tool() {
    let bin = Path::new(env!("CARGO_BIN_EXE_gmsrender"));
    let state = state_file();
    let run = |tag: &str, note: &str| {
        let out = tmp(&format!("{tag}.f32"));
        let st = Command::new(bin)
            .args([state.to_str().unwrap(), out.to_str().unwrap(), "2048", "44100", "", note])
            .status()
            .unwrap()
            .code();
        assert_eq!(st, Some(0), "{tag}");
        let bytes = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(out);
        bytes
    };
    let silent = run("none", "note=0,60,0.8");
    assert_eq!(run("junk", "note=0,60,0.8,1.0junk,0.0,0.0"), silent, "sscanf stops at junk: note dropped");
    let spaced = run("spaced", "note=0, 60, 0.8, 1.0, 0.0, 0.0, 1024");
    assert_eq!(spaced, run("plain", "note=0,60,0.8,1.0,0.0,0.0,1024"));

    let out = Command::new(bin).args(["/nonexistent-dir-lynx/nope.bin", "/tmp/x.f32", "16", "44100", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");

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
    let bin = Path::new(env!("CARGO_BIN_EXE_gmsrender"));
    let state = state_file();
    let run = |out: &Path, note: &str| -> i32 {
        Command::new(bin)
            .args([
                state.to_str().unwrap(),
                out.to_str().unwrap(),
                "2048",
                "44100",
                "",
                "blk=256",
                "bpm=120",
                "maxpoly=4",
                "songpos=2.0",
                "nofx",
                note,
            ])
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
    assert_eq!(std::fs::read(&a).unwrap().len(), 2048 * 2 * 4);
    for p in [a, b, state] {
        let _ = std::fs::remove_file(p);
    }
}

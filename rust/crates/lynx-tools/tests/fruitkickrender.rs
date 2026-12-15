// Port of tools/fruitkickrender.cpp: usage (2), unusable state (1), output length / golden hash, silent success.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// The state lynx-dsp-f's fruit_kick tests use (version 0, the first six parameters at their defaults).
fn make_state() -> Vec<u8> {
    let mut s = vec![0u8; 28];
    s[0..4].copy_from_slice(&0i32.to_le_bytes());
    for (i, v) in [0x8000_0000u32 as i32, 3600, 0x2000_0000u32 as i32, 0x2000_0000u32 as i32, 0, 0]
        .iter()
        .enumerate()
    {
        s[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    s
}

fn temp(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "fruitkickrender-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        name
    ))
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fruitkickrender")).args(args).output().unwrap()
}

fn fnv_of_f32(data: &[u8]) -> String {
    // the golden-vector hash of lynx-dsp-f's fruit_kick tests: xor the sample bits in, multiply per sample
    let mut h: u64 = 1469598103934665603;
    for c in data.chunks_exact(4) {
        h ^= u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as u64;
        h = h.wrapping_mul(1099511628211);
    }
    format!("{h:016x}")
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: fruitkickrender"));

    let f32out = temp("x.f32");
    let out = run(&["/nonexistent/state.bin", f32out.to_str().unwrap(), "100", "48000"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");
}

#[test]
fn renders_the_golden_vector() {
    let state = temp("state.bin");
    std::fs::write(&state, make_state()).unwrap();
    let out_path = temp("out.f32");
    let out = run(&[
        state.to_str().unwrap(),
        out_path.to_str().unwrap(),
        "24000",
        "48000",
        "tempo=120",
        "note=0,60,1,0,0,-1",
    ]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    let data = std::fs::read(&out_path).unwrap();
    assert_eq!(data.len(), 48000 * 4); // 24000 stereo frames
    // captured from the C++ renderReference with this input (lynx-dsp-f fruit_kick golden vector)
    assert_eq!(fnv_of_f32(&data), "02016b20a52720cb");
    assert!(data.chunks_exact(4).any(|c| c != [0, 0, 0, 0]), "not silence");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn options_change_the_render() {
    let state = temp("state.bin");
    std::fs::write(&state, make_state()).unwrap();
    let render = |extra: &[&str]| {
        let out_path = temp("o.f32");
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "4800", "48000"];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let data = std::fs::read(&out_path).unwrap();
        let _ = std::fs::remove_file(&out_path);
        data
    };
    let base = render(&["note=0,60,1,0,0,-1"]);
    assert_eq!(base.len(), 4800 * 8);
    assert_ne!(base, render(&["note=0,60,1,0,0,2400"]));
    // a tick only steps articulation records; this state has none, so the C++ render is the same
    // (tests/parity.rs compares the tick case against the C++ binary)
    assert_eq!(base, render(&["tick=0,1200", "note=0,60,1,0,0,-1"]));
    // the default state has no shaper and the engine is block-size invariant: both match the C++ render
    assert_eq!(base, render(&["render", "note=0,60,1,0,0,-1"]));
    assert_eq!(base, render(&["blk=128", "note=0,60,1,0,0,-1"]));
    let _ = std::fs::remove_file(&state);
}

#[test]
fn c_numeric_prefixes_match_cpp() {
    // C atoi/atof/sscanf read the longest valid numeric prefix: "48000abc" is 48000 and a
    // pitch field ".5e1junk" is 5 (verified byte-for-byte against the C++ tool).
    let state = temp("state.bin");
    std::fs::write(&state, make_state()).unwrap();
    let run_args = |rate: &str, extra: &[&str]| {
        let out_path = temp("o.f32");
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "4800", rate];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let data = std::fs::read(&out_path).unwrap();
        let _ = std::fs::remove_file(&out_path);
        data
    };
    let base = run_args("48000", &["note=0,60,1,0,0,-1"]);
    assert_eq!(base, run_args("48000abc", &["note=0,60,1,0,0,-1"]));
    assert_eq!(base, run_args("48000", &["tempo=140abc", "note=0,60,1,0,0,-1"]));
    assert_eq!(
        run_args("48000", &["note=0,60,1,0,5,-1"]),
        run_args("48000", &["note=0,60,1,0,.5e1junk,-1"])
    );
    assert_eq!(base, run_args("48000", &["tick=0,1200x", "note=0,60,1,0,0,-1"]));
    let _ = std::fs::remove_file(&state);
}

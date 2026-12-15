// Behaviour and cross-language parity of tools/wavetravellerrender.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_ui_k::wave_traveller::{default_state, write_state};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("wavetravellerrender-{name}-{}-{}.{}", std::process::id(), next(), name.rsplit('.').next().unwrap_or("out")))
}

fn state_file() -> PathBuf {
    let p = tmp("state.bin");
    std::fs::write(&p, write_state(&default_state())).unwrap();
    p
}

const CHANS: i32 = 2;
const LENGTH: i32 = 2048;

fn sample_file() -> PathBuf {
    let p = tmp("sample.f32");
    let mut raw = Vec::with_capacity((CHANS * LENGTH * 4) as usize);
    for i in 0..LENGTH {
        let l = ((i as f32 * 0.031).sin() * 0.5 + (i as f32 * 0.17).sin() * 0.2).clamp(-1.0, 1.0);
        let r = ((i as f32 * 0.023).sin() * 0.4 + (i as f32 * 0.11).cos() * 0.1).clamp(-1.0, 1.0);
        raw.extend_from_slice(&l.to_le_bytes());
        raw.extend_from_slice(&r.to_le_bytes());
    }
    std::fs::write(&p, raw).unwrap();
    p
}

fn args(state: &Path, sample: &Path, out: &Path) -> Vec<String> {
    [
        state.to_str().unwrap(),
        sample.to_str().unwrap(),
        &CHANS.to_string(),
        &LENGTH.to_string(),
        "48000",
        "120",
        "64",
        &LENGTH.to_string(),
        out.to_str().unwrap(),
        "on=0,60,1.0,0.0,0.0",
        "off=1024,0",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn run(bin: &Path, state: &Path, sample: &Path, out: &Path) -> i32 {
    Command::new(bin).args(args(state, sample, out)).output().unwrap().status.code().unwrap_or(-1)
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("WAVETRAVELLERRENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/wavetravellerrender");
    p.exists().then_some(p)
}

fn samples(p: &Path) -> Vec<f32> {
    std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}

#[test]
fn renders_a_deterministic_output() {
    let (state, sample) = (state_file(), sample_file());
    let (a, b) = (tmp("a.f32"), tmp("b.f32"));
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_wavetravellerrender")), &state, &sample, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_wavetravellerrender")), &state, &sample, &b), 0);
    assert_eq!(samples(&a), samples(&b));
    assert_eq!(samples(&a).len(), LENGTH as usize * 2);
    assert!(samples(&a).iter().any(|v| *v != 0.0));
    for p in [state, sample, a, b] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn usage_and_unparsed_state_exit_codes() {
    let out = Command::new(env!("CARGO_BIN_EXE_wavetravellerrender")).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = tmp("bad.bin");
    let sample = sample_file();
    let out = tmp("bad.f32");
    std::fs::write(&bad, b"nope").unwrap();
    let code = run(Path::new(env!("CARGO_BIN_EXE_wavetravellerrender")), &bad, &sample, &out);
    assert_eq!(code, 1);
    let _ = std::fs::remove_file(bad);
    let _ = std::fs::remove_file(sample);
}

#[test]
fn matches_the_cpp_wavetravellerrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/wavetravellerrender not built (see PORTING.md)");
        return;
    };
    let (state, sample) = (state_file(), sample_file());
    let a = tmp("cpp.f32");
    let b = tmp("rust.f32");
    assert_eq!(run(&cpp, &state, &sample, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_wavetravellerrender")), &state, &sample, &b), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());

    // the WT_DUMP table dump is the same text too
    let dump = |bin: &Path| {
        Command::new(bin)
            .args(args(&state, &sample, &a))
            .env("WT_DUMP", "60")
            .output()
            .unwrap()
            .stdout
    };
    assert_eq!(dump(&cpp), dump(Path::new(env!("CARGO_BIN_EXE_wavetravellerrender"))));
    for p in [state, sample, a, b] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn malformed_events_and_sample_files_match_the_cpp_tool() {
    let bin = Path::new(env!("CARGO_BIN_EXE_wavetravellerrender"));
    let state = state_file();
    let sample = sample_file();
    let run = |tag: &str, sample: &Path, events: &[&str]| {
        let out = tmp(&format!("{tag}.f32"));
        let mut a = vec![
            state.to_str().unwrap().to_string(),
            sample.to_str().unwrap().to_string(),
            CHANS.to_string(),
            LENGTH.to_string(),
            "48000".to_string(),
            "120".to_string(),
            "64".to_string(),
            LENGTH.to_string(),
            out.to_str().unwrap().to_string(),
        ];
        a.extend(events.iter().map(|s| s.to_string()));
        let r = Command::new(bin).args(&a).output().unwrap();
        let bytes = std::fs::read(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        (r, bytes)
    };

    let (r, silent) = run("none", &sample, &[]);
    assert_eq!(r.status.code(), Some(0));

    // junk after a field stops sscanf: the note is dropped
    let (_, junk) = run("junk", &sample, &["on=0,60junk,1.0,0.0,0.0"]);
    assert_eq!(junk, silent, "junk-field on= must be dropped");
    // conversions skip leading whitespace
    let (_, spaced) = run("spaced", &sample, &["on=0, 60, 1.0, 0.0, 0.0"]);
    let (_, plain) = run("plain", &sample, &["on=0,60,1.0,0.0,0.0"]);
    assert_eq!(spaced, plain);
    assert_ne!(plain, silent);

    // out-of-range and junk note ids in off= are ignored, never a panic
    let (_, oor) = run("oor", &sample, &["on=0,60,1.0,0.0,0.0", "off=100,99"]);
    let (_, held) = run("held", &sample, &["on=0,60,1.0,0.0,0.0"]);
    assert_eq!(oor, held);
    let (_, junkoff) = run("junkoff", &sample, &["on=0,60,1.0,0.0,0.0", "off=100,0junk"]);
    // sscanf's last %d reads 0 and stops at the junk: the release is applied, as in the C++ tool
    let (_, released) = run("released", &sample, &["on=0,60,1.0,0.0,0.0", "off=100,0"]);
    assert_eq!(junkoff, released, "junk after sscanf's last %d is ignored");
    assert_ne!(junkoff, held);

    // a short sample file is a hard error (the C++ fread check), exit 1
    let short = tmp("short.f32");
    let full = std::fs::read(&sample).unwrap();
    std::fs::write(&short, &full[..full.len() / 2]).unwrap();
    let (r, _) = run("short", &short, &[]);
    assert_eq!(r.status.code(), Some(1));
    let _ = std::fs::remove_file(&short);

    // a missing sample file renders over silence, exit 0 (the C++ only reads when fopen works)
    let missing = tmp("missing.f32");
    let (r, bytes) = run("missingsample", &missing, &["on=0,60,1.0,0.0,0.0"]);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(bytes.len(), LENGTH as usize * 8);

    // unwritable output: the C++ tool ignores the failed fopen and still exits 0
    let out = Command::new(bin)
        .args([
            state.to_str().unwrap(),
            sample.to_str().unwrap(),
            "2",
            "2048",
            "48000",
            "120",
            "64",
            "2048",
            "/nonexistent-dir-lynx/x.f32",
        ])
        .status()
        .unwrap();
    assert_eq!(out.code(), Some(0));

    // WT_DUMP: the key is atoi-clamped to the patch table, junk reads as 0
    for dump in ["999", "abc", "-5"] {
        let r = Command::new(bin).args(args(&state, &sample, &tmp("dump.f32"))).env("WT_DUMP", dump).output().unwrap();
        assert_eq!(r.status.code(), Some(0), "WT_DUMP={dump}");
        assert!(String::from_utf8_lossy(&r.stdout).starts_with("N "), "WT_DUMP={dump}");
    }

    for p in [state, sample] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn hex_float_event_volume_matches_decimal() {
    // C strtod: 0x1.8p-1 is a finalVol of 0.75, as sscanf("%f") parses it.
    let bin = Path::new(env!("CARGO_BIN_EXE_wavetravellerrender"));
    let (state, sample) = (state_file(), sample_file());
    let run = |out: &Path, vol: &str| -> i32 {
        let mut a = args(&state, &sample, out);
        a[9] = format!("on=0,60,{vol},0.0,0.0");
        Command::new(bin).args(&a).output().unwrap().status.code().unwrap_or(-1)
    };
    let (a, b) = (tmp("hex.f32"), tmp("dec.f32"));
    assert_eq!(run(&a, "0x1.8p-1"), 0);
    assert_eq!(run(&b, "0.75"), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    for p in [state, sample, a, b] {
        let _ = std::fs::remove_file(p);
    }
}

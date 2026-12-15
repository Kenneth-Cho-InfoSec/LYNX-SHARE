// Behaviour and cross-language parity of tools/vocodexrender.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_dsp_e::vocodex::{Engine, default_map, parse_state};

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vocodexrender-{name}-{}-{}.{}", std::process::id(), next(), name.rsplit('.').next().unwrap_or("out")))
}

/// A new FL instance's state: 24 bands, Draft off, modulator on side input 1, carrier on side input 2.
fn state_bytes() -> Vec<u8> {
    let mut d = Vec::new();
    let i32v = |d: &mut Vec<u8>, v: i32| d.extend_from_slice(&v.to_le_bytes());
    i32v(&mut d, (8 << 16) | 3);
    for m in 0..13 {
        let pts = default_map(m);
        i32v(&mut d, 3);
        i32v(&mut d, 3);
        i32v(&mut d, pts.len() as i32);
        let mut prev = 0.0;
        for (i, p) in pts.iter().enumerate() {
            let dx = p.x - prev;
            prev = p.x;
            d.extend_from_slice(&dx.to_le_bytes());
            d.extend_from_slice(&p.y.to_le_bytes());
            let rest: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, if i == 0 { 0 } else { 2 }];
            d.extend_from_slice(&rest);
        }
        for v in [0, -1, -1, -1, -1] {
            i32v(&mut d, v);
        }
    }
    for v in [1000, 0, 0, 55000, 0, 28000, 0, 55000, 1666, 1115, 0, 3500, 0, 0, 349, 100, 2000, 0, 250, 128] {
        i32v(&mut d, v);
    }
    for v in [0, 2, 0, 24, 1, 1, 2] {
        i32v(&mut d, v);
    }
    d.extend_from_slice(&[0, 1, 1, 1, 1, 1, 0, 1]);
    let mut axis = [0u8; 13];
    axis[3] = 1;
    axis[4] = 1;
    d.extend_from_slice(&axis);
    d.push(0); // no tone
    i32v(&mut d, 1);
    i32v(&mut d, 60);
    d
}

/// Deterministic interleaved stereo: a tone plus an LCG noise floor.
fn signal(frames: usize, seed: u32, hz: f64) -> Vec<f32> {
    let mut lcg = seed;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (lcg >> 8) as f64 / 16777216.0 * 0.1 - 0.05;
        let s = 0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin() + noise;
        out.push(s as f32);
        out.push((s * 0.7) as f32);
    }
    out
}

fn write_f32(path: &Path, data: &[f32]) {
    let mut bytes = Vec::with_capacity(data.len() * 4);
    for s in data {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn read_f32(path: &Path) -> Vec<f32> {
    std::fs::read(path)
        .unwrap()
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

struct Files {
    state: PathBuf,
    modul: PathBuf,
    carrier: PathBuf,
    own: PathBuf,
}

const FRAMES: usize = 2048;
const BLOCK: usize = 512;

fn files() -> Files {
    let f = Files { state: tmp("state.bin"), modul: tmp("mod.f32"), carrier: tmp("car.f32"), own: tmp("own.f32") };
    std::fs::write(&f.state, state_bytes()).unwrap();
    write_f32(&f.modul, &signal(FRAMES, 1, 220.0));
    write_f32(&f.carrier, &signal(FRAMES, 2, 330.0));
    write_f32(&f.own, &signal(FRAMES, 3, 440.0));
    f
}

fn run(bin: &Path, f: &Files, out: &Path) -> i32 {
    Command::new(bin)
        .args([
            f.state.to_str().unwrap(),
            f.modul.to_str().unwrap(),
            f.carrier.to_str().unwrap(),
            f.own.to_str().unwrap(),
            out.to_str().unwrap(),
            "48000",
            "512",
            "modk=1",
            "cark=2",
        ])
        .output()
        .unwrap()
        .status
        .code()
        .unwrap_or(-1)
}

#[test]
fn renders_the_reference_output() {
    let f = files();
    let out = tmp("rust.f32");
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_vocodexrender")), &f, &out), 0);

    let state = parse_state(&state_bytes()).unwrap();
    let modul = signal(FRAMES, 1, 220.0);
    let carrier = signal(FRAMES, 2, 330.0);
    let own = signal(FRAMES, 3, 440.0);
    let mut engine = Engine::new();
    engine.prepare(&state, 48000.0, BLOCK, state.draft());
    let mut expected = vec![0.0f32; FRAMES * 2];
    for n0 in (0..FRAMES).step_by(BLOCK) {
        let len = BLOCK.min(FRAMES - n0);
        engine.process(
            &own[2 * n0..2 * n0 + 2 * len],
            &modul[2 * n0..2 * n0 + 2 * len],
            &carrier[2 * n0..2 * n0 + 2 * len],
            &mut expected[2 * n0..2 * n0 + 2 * len],
            len,
        );
    }
    let got = read_f32(&out);
    assert_eq!(got.len(), expected.len());
    for (i, (g, e)) in got.iter().zip(&expected).enumerate() {
        assert_eq!(g.to_bits(), e.to_bits(), "sample {i}");
    }
    for p in [out, f.state, f.modul, f.carrier, f.own] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let bin = env!("CARGO_BIN_EXE_vocodexrender");
    let out = Command::new(bin).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("usage: vocodexrender "));

    let bad = tmp("bad.bin");
    std::fs::write(&bad, b"nope").unwrap();
    let out = Command::new(bin).args([bad.to_str().unwrap(), "/tmp/x.f32", "-", "-", "/tmp/y.f32", "48000", "512"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "not a Vocodex state\n");
    let _ = std::fs::remove_file(bad);
}

fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("VOCODEXRENDER_CPP") {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/vocodexrender");
    p.exists().then_some(p)
}

#[test]
fn matches_the_cpp_vocodexrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/vocodexrender not built (see PORTING.md)");
        return;
    };
    let f = files();
    let a = tmp("cpp.f32");
    let b = tmp("rust.f32");
    assert_eq!(run(&cpp, &f, &a), 0);
    assert_eq!(run(Path::new(env!("CARGO_BIN_EXE_vocodexrender")), &f, &b), 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    for p in [a, b, f.state, f.modul, f.carrier, f.own] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn option_prefixes_dash_inputs_and_bad_files_match_the_cpp_tool() {
    let bin = Path::new(env!("CARGO_BIN_EXE_vocodexrender"));
    let f = files();
    let run = |tag: &str, modul: &Path, car: &str, own: &str, extra: &[&str]| {
        let out = tmp(&format!("{tag}.f32"));
        let mut cmd = Command::new(bin);
        cmd.args([f.state.to_str().unwrap(), modul.to_str().unwrap(), car, own, out.to_str().unwrap(), "48000", "512"]);
        cmd.args(extra);
        let st = cmd.status().unwrap().code();
        let bytes = std::fs::read(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        (st, bytes)
    };

    // sscanf("%63[^=]=%d") takes the numeric prefix of the value
    let (c1, a) = run("modk2", &f.modul, f.carrier.to_str().unwrap(), f.own.to_str().unwrap(), &["modk=2"]);
    let (c2, b) = run("modk2junk", &f.modul, f.carrier.to_str().unwrap(), f.own.to_str().unwrap(), &["modk=2junk"]);
    assert_eq!((c1, c2), (Some(0), Some(0)));
    assert_eq!(a, b, "modk=2junk must parse as modk=2");

    // '-' car/own: silence on those slots, output still frames-long
    let (c, bytes) = run("dash", &f.modul, "-", "-", &[]);
    assert_eq!(c, Some(0));
    assert_eq!(bytes.len(), FRAMES * 2 * 4);

    // missing modulator file: empty input, empty output, exit 0 (as the C++ reads it)
    let missing = tmp("nomod.f32");
    let (c, bytes) = run("missingmod", &missing, "-", "-", &[]);
    assert_eq!(c, Some(0));
    assert!(bytes.is_empty());

    // a trailing partial float in the modulator is dropped (bytes/4 in C++)
    let odd = tmp("oddmod.f32");
    let mut raw = std::fs::read(&f.modul).unwrap();
    raw.extend_from_slice(&[0xAA, 0xBB]);
    std::fs::write(&odd, &raw).unwrap();
    let (c1, a) = run("even", &f.modul, f.carrier.to_str().unwrap(), f.own.to_str().unwrap(), &[]);
    let (c2, b) = run("odd", &odd, f.carrier.to_str().unwrap(), f.own.to_str().unwrap(), &[]);
    assert_eq!((c1, c2), (Some(0), Some(0)));
    assert_eq!(a, b);
    let _ = std::fs::remove_file(&odd);

    // truncated state is not a Vocodex state
    let trunc = tmp("trunc.bin");
    let full = state_bytes();
    std::fs::write(&trunc, &full[..full.len() / 2]).unwrap();
    let out = Command::new(bin)
        .args([trunc.to_str().unwrap(), f.modul.to_str().unwrap(), "-", "-", "/tmp/y.f32", "48000", "512"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "not a Vocodex state\n");
    let _ = std::fs::remove_file(&trunc);

    // unwritable output -> exit 1
    let st = Command::new(bin)
        .args([
            f.state.to_str().unwrap(),
            f.modul.to_str().unwrap(),
            "-",
            "-",
            "/nonexistent-dir-lynx/y.f32",
            "48000",
            "512",
        ])
        .status()
        .unwrap()
        .code();
    assert_eq!(st, Some(1));
    for p in [f.state, f.modul, f.carrier, f.own] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn wrapping_draft_value_matches_state_default() {
    // C sscanf("%d") wraps modulo 2^32: draft=4294967296 is draft=0, i.e.
    // the value is read as 0... draft >= 0 in the tool then forces draft
    // off, which for this state (Draft off) is the same render as no arg.
    // A saturating parse would give a nonzero draft and a different render.
    let bin = Path::new(env!("CARGO_BIN_EXE_vocodexrender"));
    let f = files();
    let (a, b) = (tmp("base.f32"), tmp("wrap.f32"));
    assert_eq!(run(bin, &f, &a), 0);
    let code = Command::new(bin)
        .args([
            f.state.to_str().unwrap(),
            f.modul.to_str().unwrap(),
            f.carrier.to_str().unwrap(),
            f.own.to_str().unwrap(),
            b.to_str().unwrap(),
            "48000",
            "512",
            "modk=1",
            "cark=2",
            "draft=4294967296",
        ])
        .output()
        .unwrap()
        .status
        .code()
        .unwrap_or(-1);
    assert_eq!(code, 0);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    for p in [a, b, f.state, f.modul, f.carrier, f.own] {
        let _ = std::fs::remove_file(p);
    }
}

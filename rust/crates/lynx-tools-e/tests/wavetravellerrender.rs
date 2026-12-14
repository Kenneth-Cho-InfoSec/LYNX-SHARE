// Port of tools/wavetravellerrender.cpp: the CLI, the state dump, the error paths and the rendered output.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_ui_k::wave_traveller as wt;

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "wavetravellerrender-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn write_state(path: &Path) -> Vec<u8> {
    let mut st = wt::default_state();
    let p = &mut st.patches[60];
    p.wave = vec![wt::new_point(0.0, 0.0), wt::new_point(1.0, 1.0)];
    p.vol = vec![wt::new_point(0.0, 1.0), wt::new_point(1.0, 1.0)];
    p.rebuild();
    let bytes = wt::write_state(&st);
    std::fs::write(path, &bytes).unwrap();
    bytes
}

fn write_sample(path: &Path, frames: usize) {
    let mut bytes = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        let v = (std::f64::consts::TAU * i as f64 / 64.0).sin() as f32;
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_wavetravellerrender")).args(args).output().unwrap()
}

#[test]
fn too_few_arguments_is_a_usage_error() {
    let o = run(&["state.bin"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("usage: wavetravellerrender"));
}

#[test]
fn a_bad_state_exits_1() {
    let dir = temp_dir("badstate");
    let state = dir.join("state.bin");
    std::fs::write(&state, b"not a state").unwrap();
    let sample = dir.join("sample.f32");
    write_sample(&sample, 256);
    let out = dir.join("out.f32");
    let args = [
        state.to_str().unwrap(),
        sample.to_str().unwrap(),
        "1",
        "256",
        "44100",
        "120",
        "64",
        "256",
        out.to_str().unwrap(),
    ];
    let o = run(&args);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("state not parsed"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wt_dump_prints_the_tables() {
    let dir = temp_dir("dump");
    let state = dir.join("state.bin");
    write_state(&state);
    let o = Command::new(env!("CARGO_BIN_EXE_wavetravellerrender"))
        .args([state.to_str().unwrap(), "-", "1", "0", "44100", "120", "64", "0", "-"])
        .env("WT_DUMP", "60")
        .output()
        .unwrap();
    assert!(o.status.success());
    let s = String::from_utf8(o.stdout).unwrap();
    assert!(s.starts_with("N "), "{s}");
    assert!(s.contains("\nV "), "{s}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renders_a_note() {
    let dir = temp_dir("render");
    let state = dir.join("state.bin");
    write_state(&state);
    let sample = dir.join("sample.f32");
    write_sample(&sample, 2000);
    let out = dir.join("out.f32");
    let args = [
        state.to_str().unwrap(),
        sample.to_str().unwrap(),
        "1",
        "2000",
        "44100",
        "120",
        "64",
        "2000",
        out.to_str().unwrap(),
        "on=0,60,1.0,0.0,0.0",
    ];
    let o = run(&args);
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    let b = std::fs::read(&out).unwrap();
    assert_eq!(b.len(), 2000 * 2 * 4);
    assert!(b.iter().any(|&x| x != 0), "silent render");
    let _ = std::fs::remove_dir_all(&dir);
}

// Cross-language parity: build-cpp/wavetravellerrender (made by scripts/build-oracles.sh).
fn oracle() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/wavetravellerrender");
    p.exists().then_some(p)
}

#[test]
fn output_matches_the_cpp_wavetravellerrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/wavetravellerrender not built (scripts/build-oracles.sh)");
        return;
    };
    let dir = temp_dir("parity");
    let state = dir.join("state.bin");
    write_state(&state);
    let sample = dir.join("sample.f32");
    write_sample(&sample, 4000);
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_wavetravellerrender"));

    let dump_args = |bin: &Path| {
        let mut c = Command::new(bin);
        c.args([state.to_str().unwrap(), "-", "1", "0", "44100", "120", "64", "0", "-"])
            .env("WT_DUMP", "60");
        c.output().unwrap()
    };
    assert_eq!(dump_args(&cpp).stdout, dump_args(&rust).stdout);

    let cpp_out = dir.join("cpp.f32");
    let rust_out = dir.join("rust.f32");
    let args = |out: &Path| {
        vec![
            state.to_str().unwrap().to_string(),
            sample.to_str().unwrap().to_string(),
            "1".into(),
            "4000".into(),
            "44100".into(),
            "120".into(),
            "64".into(),
            "4000".into(),
            out.to_str().unwrap().to_string(),
            "on=0,60,1.0,0.0,0.0".into(),
            "on=1200,64,0.5,-0.2,10.0,0.3".into(),
            "off=3000,1".into(),
        ]
    };
    let a = args(&cpp_out);
    let b = args(&rust_out);
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let b: Vec<&str> = b.iter().map(String::as_str).collect();
    let ca = Command::new(&cpp).args(&a).output().unwrap();
    let rb = Command::new(&rust).args(&b).output().unwrap();
    assert_eq!(ca.status.code(), rb.status.code());
    assert_eq!(std::fs::read(&cpp_out).unwrap(), std::fs::read(&rust_out).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

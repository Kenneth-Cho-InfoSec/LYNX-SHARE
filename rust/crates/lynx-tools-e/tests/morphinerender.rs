// Port of tools/morphinerender.cpp: the CLI, the error paths and the rendered float output.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STATE: &[u8] = include_bytes!("data/morphine-default.bin");

fn temp(tag: &str, ext: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "morphinerender-{tag}-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        ext
    ))
}

fn state_file() -> PathBuf {
    let p = temp("state", "bin");
    std::fs::write(&p, STATE).unwrap();
    p
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_morphinerender")).args(args).output().unwrap()
}

#[test]
fn renders_a_note_to_interleaved_stereo() {
    let state = state_file();
    let out = temp("out", "f32");
    let o = run(&[
        state.to_str().unwrap(),
        out.to_str().unwrap(),
        "4800",
        "48000",
        "-",
        "bpm=120",
        "note=0,60,1.0,1.0,0.0,0.0,-1",
    ]);
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    let b = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&out);
    assert_eq!(b.len(), 4800 * 2 * 4);
    assert!(b.iter().any(|&x| x != 0), "silent render");
}

#[test]
fn an_unusable_state_exits_1() {
    let state = temp("empty", "bin");
    std::fs::write(&state, b"SSLF").unwrap();
    let out = temp("unused", "f32");
    let o = run(&[state.to_str().unwrap(), out.to_str().unwrap(), "100", "48000", "-"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("state not usable"));
    let _ = std::fs::remove_file(&state);
}

#[test]
fn too_few_arguments_is_a_usage_error() {
    let o = run(&["state.bin"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("usage: morphinerender"));
}

// Cross-language parity, when a C++ morphinerender binary is available: build-cpp/morphinerender or the
// LYNX_CPP_MORPHINERENDER environment variable (the tool has no CMake target of its own).
fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LYNX_CPP_MORPHINERENDER") {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/morphinerender");
    p.exists().then_some(p)
}

fn run_bin(bin: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin).args(args).output().unwrap()
}

#[test]
fn output_matches_the_cpp_morphinerender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: no C++ morphinerender");
        return;
    };
    let state = state_file();
    let cpp_out = temp("cpp", "f32");
    let rust_out = temp("rust", "f32");
    let args = |out: &Path| {
        vec![
            state.to_str().unwrap().to_string(),
            out.display().to_string(),
            "4800".into(),
            "48000".into(),
            "-".into(),
            "bpm=120".into(),
            "blk=64".into(),
            "note=0,60,1.0,1.0,0.0,0.0,-1".into(),
            "note=2400,64,0.5,0.5,-0.2,10.0,4000".into(),
        ]
    };
    let a = args(&cpp_out);
    let b = args(&rust_out);
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let b: Vec<&str> = b.iter().map(String::as_str).collect();
    let ca = run_bin(&cpp, &a);
    let rb = run_bin(Path::new(env!("CARGO_BIN_EXE_morphinerender")), &b);
    assert_eq!(ca.status.code(), rb.status.code());
    assert_eq!(std::fs::read(&cpp_out).unwrap(), std::fs::read(&rust_out).unwrap());
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&cpp_out);
    let _ = std::fs::remove_file(&rust_out);
}

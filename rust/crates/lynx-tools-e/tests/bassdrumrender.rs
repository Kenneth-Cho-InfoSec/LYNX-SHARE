// Port of tools/bassdrumrender.cpp: the CLI, the error paths and the rendered float output.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "bassdrumrender-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

// a 1024-sample sine as a 16-bit PCM mono WAV, the shape of FL's `sounddata`
fn write_sounddata(path: &Path) {
    let n = 1024usize;
    let mut data = Vec::new();
    for i in 0..n {
        let s = (32767.0 * (std::f64::consts::TAU * i as f64 / n as f64).sin()) as i16;
        data.extend_from_slice(&s.to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&44100u32.to_le_bytes());
    w.extend_from_slice(&(44100u32 * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    std::fs::write(path, w).unwrap();
}

fn write_state(path: &Path) {
    let mut s = vec![0u8; 0x50C + 23 * 4];
    s[0..4].copy_from_slice(b"SSLF");
    s[8..12].copy_from_slice(&0x4b696b31i32.to_le_bytes());
    std::fs::write(path, s).unwrap();
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bassdrumrender")).args(args).output().unwrap()
}

#[test]
fn renders_a_note() {
    let dir = temp_dir("render");
    write_sounddata(&dir.join("sounddata"));
    let state = dir.join("state.bin");
    write_state(&state);
    let out = dir.join("out.f32");
    let o = run(&[
        state.to_str().unwrap(),
        out.to_str().unwrap(),
        "4800",
        "48000",
        dir.to_str().unwrap(),
        "blk=64",
        "note=0,60,1.0,1.0,0.0,0.0,-1",
    ]);
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    let b = std::fs::read(&out).unwrap();
    assert_eq!(b.len(), 4800 * 2 * 4);
    assert!(b.iter().any(|&x| x != 0), "silent render");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_table_exits_1() {
    let dir = temp_dir("notable");
    let state = dir.join("state.bin");
    write_state(&state);
    let o = run(&[state.to_str().unwrap(), "out.f32", "100", "48000", dir.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("state or table not usable"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn too_few_arguments_is_a_usage_error() {
    let o = run(&["state.bin"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("usage: bassdrumrender"));
}

// Cross-language parity: build-cpp/bassdrumrender (made by scripts/build-oracles.sh).
fn oracle() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/bassdrumrender");
    p.exists().then_some(p)
}

#[test]
fn output_matches_the_cpp_bassdrumrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/bassdrumrender not built (scripts/build-oracles.sh)");
        return;
    };
    let dir = temp_dir("parity");
    write_sounddata(&dir.join("sounddata"));
    let state = dir.join("state.bin");
    write_state(&state);
    let cpp_out = dir.join("cpp.f32");
    let rust_out = dir.join("rust.f32");
    let args = |out: &Path| {
        vec![
            state.to_str().unwrap().to_string(),
            out.to_str().unwrap().to_string(),
            "4800".into(),
            "48000".into(),
            dir.to_str().unwrap().to_string(),
            "blk=64".into(),
            "note=0,60,1.0,1.0,0.0,0.0,-1".into(),
            "note=2400,64,0.5,0.5,-0.2,10.0,4000".into(),
        ]
    };
    let a = args(&cpp_out);
    let b = args(&rust_out);
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let b: Vec<&str> = b.iter().map(String::as_str).collect();
    let ca = Command::new(&cpp).args(&a).output().unwrap();
    let rb = Command::new(env!("CARGO_BIN_EXE_bassdrumrender")).args(&b).output().unwrap();
    assert_eq!(ca.status.code(), rb.status.code());
    assert_eq!(std::fs::read(&cpp_out).unwrap(), std::fs::read(&rust_out).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

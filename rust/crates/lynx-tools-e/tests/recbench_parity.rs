// Cross-language parity: the Rust recbench must write the same take WAVs and the same deterministic fields of its
// RESULT line as the C++ recbench. The timing, instruction and OS-counter fields are machine measurements and are
// deliberately not compared. Skipped when the C++ oracle has not been built (rust/scripts/cpp-baseline.sh).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn oracle() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/recbench");
    p.exists().then_some(p)
}

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "recbench-parity-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    p
}

fn run(bin: &Path, dir: &Path) -> String {
    let out = Command::new(bin)
        .args([
            "--dir",
            dir.to_str().unwrap(),
            "--takes",
            "2",
            "--seconds",
            "0.03",
            "--rate",
            "48000",
            "--block",
            "64",
            "--channels",
            "2",
            "--format",
            "float32",
            "--sync",
            "0.1",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}: {}", bin.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

// the fields that do not depend on the machine or its timing
fn deterministic(line: &str) -> (String, String) {
    let head = line.split(" | make ").next().unwrap().to_string();
    let tail = format!("| lost {}", line.rsplit("| lost ").next().unwrap());
    (head, tail)
}

#[test]
fn output_matches_the_cpp_recbench() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/recbench not built");
        return;
    };
    let cpp_dir = temp_dir("cpp");
    let rust_dir = temp_dir("rust");
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_recbench"));

    let cpp_out = run(&cpp, &cpp_dir);
    let rust_out = run(&rust, &rust_dir);
    assert_eq!(deterministic(&cpp_out), deterministic(&rust_out), "cpp: {cpp_out}\nrust: {rust_out}");

    for k in 0..2 {
        let name = format!("take{k}.wav");
        let a = std::fs::read(cpp_dir.join(&name)).unwrap();
        let b = std::fs::read(rust_dir.join(&name)).unwrap();
        assert_eq!(a, b, "{name} differs");
    }

    let _ = std::fs::remove_dir_all(&cpp_dir);
    let _ = std::fs::remove_dir_all(&rust_dir);
}

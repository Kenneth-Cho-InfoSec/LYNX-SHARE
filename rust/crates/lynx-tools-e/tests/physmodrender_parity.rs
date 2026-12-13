// Cross-language parity: the Rust physmodrender against the C++ one in build-cpp. The info table, the rendered
// notes and the deterministic bench lines (modes, active voices, table sizes, output hash) must match; the timings,
// instruction counts, CPU path and the engine's memory footprint are machine/port measurements and are not compared.
// Skipped when the C++ oracle has not been built (rust/scripts/cpp-baseline.sh).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn oracle() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../build-cpp/physmodrender");
    p.exists().then_some(p)
}

fn temp(tag: &str, ext: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "physmodrender-parity-{tag}-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        ext
    ))
}

fn run(bin: &Path, args: &[&str]) -> String {
    let out = Command::new(bin).args(args).output().unwrap();
    assert!(out.status.success(), "{}: {}", bin.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn output_matches_the_cpp_physmodrender() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/physmodrender not built");
        return;
    };
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_physmodrender"));

    // the compiled-in tables
    assert_eq!(run(&cpp, &["info"]), run(&rust, &["info"]));

    // one note, byte for byte
    let a = temp("cpp", "wav");
    let b = temp("rust", "wav");
    let args = |p: &Path| {
        vec![
            "note".to_string(),
            p.display().to_string(),
            "2".into(),
            "60".into(),
            "0.8".into(),
            "0.1".into(),
            "--rate".into(),
            "48000".into(),
            "--set".into(),
            "1=0.5".into(),
            "--set".into(),
            "4=0.3".into(),
            "--release".into(),
            "0.05".into(),
        ]
    };
    let aa = args(&a);
    let bb = args(&b);
    let aa: Vec<&str> = aa.iter().map(String::as_str).collect();
    let bb: Vec<&str> = bb.iter().map(String::as_str).collect();
    run(&cpp, &aa);
    run(&rust, &bb);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap(), "note WAV differs");
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);

    // the bench's deterministic lines
    let cargs = ["bench", "--model", "2", "--voices", "8", "--seconds", "0.02", "--reps", "1"];
    let c = run(&cpp, &cargs);
    let r = run(&rust, &cargs);
    let line = |t: &str, prefix: &str| {
        t.lines().find(|l| l.starts_with(prefix)).unwrap_or("").to_string()
    };
    assert_eq!(line(&c, "modes per voice"), line(&r, "modes per voice"));
    assert_eq!(line(&c, "output hash"), line(&r, "output hash"));
    let tables = |t: &str| line(t, "engine memory").split("; tables ").nth(1).unwrap_or("").to_string();
    assert_eq!(tables(&c), tables(&r));
}

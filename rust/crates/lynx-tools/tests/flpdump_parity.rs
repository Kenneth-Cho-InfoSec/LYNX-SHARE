// Cross-language parity: the Rust flpdump must print exactly what the C++ flpdump prints for the
// same .flp. Skipped when the C++ oracle has not been built (rust/scripts/cpp-baseline.sh).

use std::path::PathBuf;
use std::process::Command;

use lynx_formats::flp::Project;
use lynx_formats::flp_write::{WriteOptions, write_project};

fn oracle() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../build-cpp/flpdump");
    p.exists().then_some(p)
}

fn run(bin: &PathBuf, args: &[&str]) -> String {
    let out = Command::new(bin).args(args).output().unwrap();
    assert!(out.status.success(), "{}: {}", bin.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn output_matches_the_cpp_flpdump() {
    let Some(cpp) = oracle() else {
        eprintln!("skipped: build-cpp/flpdump not built");
        return;
    };

    let mut p = Project::default();
    p.title = "parity".into();
    p.artist = "lynx".into();
    p.genre = "test".into();
    p.tempo = 140.0;
    let path = std::env::temp_dir().join(format!("flpdump-parity-{}.flp", std::process::id()));
    std::fs::write(&path, write_project(&p, &WriteOptions::default())).unwrap();
    let file = path.to_str().unwrap();
    let rust = PathBuf::from(env!("CARGO_BIN_EXE_flpdump"));

    for args in [vec![file], vec!["--events", file]] {
        assert_eq!(run(&cpp, &args), run(&rust, &args), "args: {args:?}");
    }
    let _ = std::fs::remove_file(&path);
}

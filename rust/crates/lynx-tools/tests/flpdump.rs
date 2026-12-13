// Port of tools/flpdump.cpp: dump a written project and check the formatted output.

use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_formats::flp::Project;
use lynx_formats::flp_write::{WriteOptions, write_project};

fn write_sample() -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut p = Project::default();
    p.title = "rust-port".into();
    p.artist = "lynx".into();
    p.tempo = 123.456;
    let bytes = write_project(&p, &WriteOptions::default());
    // tests run in parallel: a per-call suffix keeps them from deleting each other's file
    let path = std::env::temp_dir().join(format!(
        "flpdump-{}-{}.flp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn dumps_a_project_header() {
    let path = write_sample();
    let out = Command::new(env!("CARGO_BIN_EXE_flpdump"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Title      : rust-port"), "{text}");
    assert!(text.contains("Artist     : lynx"), "{text}");
    assert!(text.contains("Tempo      : 123.456 BPM"), "{text}");
    assert!(text.contains("Mixer: "), "{text}");
}

#[test]
fn events_mode_lists_event_ids() {
    let path = write_sample();
    let out = Command::new(env!("CARGO_BIN_EXE_flpdump"))
        .args(["--events", path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("event"), "{text}");
    assert!(text.contains("0x"), "{text}");
}

#[test]
fn missing_file_is_an_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_flpdump"))
        .arg("/nonexistent/nope.flp")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("could not open"));
}

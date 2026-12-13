// Port of tools/physmodrender.cpp: the note renders (mono float WAV), the batch list and the info table.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp(tag: &str, ext: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "physmodrender-{tag}-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        ext
    ))
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_physmodrender")).args(args).output().unwrap()
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[test]
fn info_lists_every_model() {
    let out = run(&["info"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for name in ["Marimba", "Vibraphone", "Xylophone", "Glockenspiel", "Tubular", "Kalimba"] {
        assert!(text.contains(name), "{name} missing from {text}");
    }
    assert_eq!(text.lines().count(), 6, "{text}");
    assert!(text.contains("provenance "), "{text}");
}

#[test]
fn note_writes_a_mono_float_wav() {
    let path = temp("note", "wav");
    let out = run(&[
        "note",
        path.to_str().unwrap(),
        "2",
        "60",
        "0.8",
        "0.1",
        "--rate",
        "48000",
        "--set",
        "1=0.5",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let w = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    // 0.1 s at 48 kHz = 4800 frames of mono 32-bit float
    assert_eq!(w.len(), 44 + 4800 * 4);
    assert_eq!(&w[0..4], b"RIFF");
    assert_eq!(&w[8..12], b"WAVE");
    assert_eq!(u32_at(&w, 24), 48000); // rate
    assert_eq!(u32_at(&w, 40), 4800 * 4); // data size
    assert!(w[44..].iter().any(|&b| b != 0), "silent render");
}

#[test]
fn notes_renders_a_batch_list() {
    let a = temp("batch-a", "wav");
    let b = temp("batch-b", "wav");
    let list = temp("batch", "txt");
    std::fs::write(
        &list,
        format!(
            "# out model key velocity seconds\n{} 0 60 0.8 0.05\n{} 3 64 0.5 0.05 cents=10\n",
            a.display(),
            b.display()
        ),
    )
    .unwrap();
    let out = run(&["notes", list.to_str().unwrap(), "--rate", "44100"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "rendered 2 notes, 0 failed");
    assert!(a.exists() && b.exists());
    let _ = std::fs::remove_file(a);
    let _ = std::fs::remove_file(b);
    let _ = std::fs::remove_file(list);
}

#[test]
fn an_unknown_subcommand_is_a_usage_error() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: physmodrender"));
}

// Port of tools/oggdecode.cpp: FAIL lines, the H line fields, -o planar output, exit code 0 throughout.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn tone() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lynx-codecs/tests/fixtures/tone.ogg")
}

fn temp(suffix: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "oggdecode-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        suffix
    ))
}

fn run(args: &[&str]) -> (String, Option<i32>) {
    let out = Command::new(env!("CARGO_BIN_EXE_oggdecode")).args(args).output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), out.status.code())
}

#[test]
fn missing_and_garbage_files_fail_with_exit_0() {
    let (text, code) = run(&["/nonexistent/nope.ogg"]);
    assert_eq!(code, Some(0));
    assert_eq!(text, "FAIL | /nonexistent/nope.ogg\n");

    let junk = temp("ogg");
    std::fs::write(&junk, b"not an ogg file").unwrap();
    let (text, code) = run(&[junk.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(text, format!("FAIL | {}\n", junk.display()));
    let _ = std::fs::remove_file(&junk);
}

#[test]
fn decodes_the_tone_fixture() {
    let path = tone();
    let (text, code) = run(&[path.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    let line = text.trim_end();
    let (head, shown) = line.split_once(" | ").unwrap();
    assert_eq!(shown, path.to_str().unwrap());
    let f: Vec<&str> = head.split_whitespace().collect();
    assert_eq!(f[0], "H");
    assert_eq!(f[1].len(), 16);
    assert!(f[1].chars().all(|c| c.is_ascii_hexdigit()));
    // 11025 frames, 2 channels, 22050 Hz (the fixture lynx-codecs decodes)
    assert_eq!(&f[2..5], ["11025", "2", "22050"]);
}

#[test]
fn dash_o_writes_the_first_files_planar_samples() {
    let out_path = temp("f32");
    let tone = tone();
    let (text, code) = run(&["-o", out_path.to_str().unwrap(), tone.to_str().unwrap(), "/nonexistent/nope.ogg"]);
    assert_eq!(code, Some(0));
    assert!(text.contains("FAIL | /nonexistent/nope.ogg\n"), "{text}");
    let data = std::fs::read(&out_path).unwrap();
    assert_eq!(data.len(), 11025 * 2 * 4);
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn no_arguments_prints_nothing_and_exits_0() {
    let (text, code) = run(&[]);
    assert_eq!(code, Some(0));
    assert!(text.is_empty());
}

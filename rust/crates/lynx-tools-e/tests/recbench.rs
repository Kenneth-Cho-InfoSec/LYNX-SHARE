// Port of tools/recbench.cpp: the recording path without an audio device (TakeStream + WavTakeWriter) and the
// WAV files it leaves.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_engine::take_recording::read_wav;

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "recbench-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&p);
    p
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_recbench")).args(args).output().unwrap()
}

#[test]
fn missing_dir_is_a_usage_error() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: recbench"));
}

#[test]
fn writes_one_take_per_channel_pair_in_the_chosen_format() {
    let dir = temp_dir("float");
    let out = run(&[
        "--dir",
        dir.to_str().unwrap(),
        "--takes",
        "2",
        "--seconds",
        "0.02",
        "--rate",
        "48000",
        "--block",
        "64",
        "--format",
        "float32",
        "--sync",
        "0.1",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("RESULT takes=2 rate=48000 block=64 ch=2 sync=0.1s"), "{text}");
    assert!(text.contains("lost 0 frames"), "{text}");
    // 0.02 s at 48 kHz in 64-frame blocks = 15 blocks = 960 frames per take
    assert!(text.ends_with("written 1920 of 1920\n"), "{text}");

    for k in 0..2 {
        let path = dir.join(format!("take{k}.wav"));
        assert!(path.exists(), "{}", path.display());
        let mut channels = Vec::new();
        let mut rate = 0.0;
        assert!(read_wav(path.to_str().unwrap(), &mut channels, Some(&mut rate)));
        assert_eq!(rate, 48000.0);
        assert_eq!(channels.len(), 2);
        assert!(channels.iter().all(|c| c.len() == 960), "{channels:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pcm16_takes_have_a_16_bit_payload_and_takes_is_clamped() {
    let dir = temp_dir("pcm16");
    let out = run(&[
        "--dir",
        dir.to_str().unwrap(),
        "--takes",
        "0", // clamped to 1
        "--seconds",
        "0.01",
        "--rate",
        "48000",
        "--block",
        "16",
        "--format",
        "pcm16",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("RESULT takes=1 "), "{text}");
    let path = dir.join("take0.wav");
    // 0.01 s at 48 kHz in 16-frame blocks = 30 blocks = 480 frames, stereo 16 bit
    let size = std::fs::metadata(&path).unwrap().len();
    assert_eq!(size, 44 + 480 * 2 * 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_directory_is_created_when_missing() {
    let dir = temp_dir("nested").join("a").join("b");
    let out = run(&["--dir", dir.to_str().unwrap(), "--takes", "1", "--seconds", "0.005"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(Path::new(&dir).join("take0.wav").exists());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap());
}

// Cross-language parity and behaviour of tools/comparewav.cpp.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn write_wav(path: &Path, samples: &[f32], rate: u32, channels: u16) {
    let bits = 16u16;
    let block = channels * bits / 8;
    let data_len = samples.len() as u32 * bits as u32 / 8;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * block as u32).to_le_bytes());
    b.extend_from_slice(&block.to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

fn temp_pair() -> (PathBuf, PathBuf) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let a = dir.join(format!("cw-a-{}-{n}.wav", std::process::id()));
    let b = dir.join(format!("cw-b-{}-{n}.wav", std::process::id()));
    let rate = 44100;
    let n_samples = rate as usize;
    let reference: Vec<f32> = (0..n_samples)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin())
        .collect();
    let test: Vec<f32> = reference.iter().map(|v| v * 0.5).collect();
    write_wav(&a, &reference, rate, 2);
    write_wav(&b, &test, rate, 2);
    (a, b)
}

fn run(bin: &Path, a: &Path, b: &Path) -> String {
    let out = Command::new(bin).args([a, b]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn reports_levels_and_correlation() {
    let (a, b) = temp_pair();
    let text = run(Path::new(env!("CARGO_BIN_EXE_comparewav")), &a, &b);
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    assert!(text.contains("RMS level:"), "{text}");
    assert!(text.contains("difference -6.0"), "{text}");
    assert!(text.contains("peak:"), "{text}");
    assert!(text.contains("octaves (dB test"), "{text}");
    assert!(text.contains("brightness (centroid):"), "{text}");
    assert!(text.contains("envelope: correlation 1.00"), "{text}");
}

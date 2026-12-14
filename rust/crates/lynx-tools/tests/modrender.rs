// Port of tools/modrender.cpp: usage (2), cannot load (1), the WAV header and the "<out>: X.XX s" line.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// The same small 4-channel ProTracker module as lynx-xmp's render test: one looping square sample,
/// a C-3 note on row 0 and a volume-0 command on row 32.
fn make_mod() -> Vec<u8> {
    let mut b = vec![0u8; 1084];
    b[..9].copy_from_slice(b"test.mod ");
    let h = 20;
    b[h..h + 6].copy_from_slice(b"square");
    b[h + 22..h + 24].copy_from_slice(&64u16.to_be_bytes());
    b[h + 25] = 64;
    b[h + 26..h + 28].copy_from_slice(&0u16.to_be_bytes());
    b[h + 28..h + 30].copy_from_slice(&64u16.to_be_bytes());
    b[950] = 1;
    b[951] = 0;
    b[1080..1084].copy_from_slice(b"M.K.");
    let mut pat = vec![0u8; 64 * 4 * 4];
    let put = |pat: &mut [u8], row: usize, ch: usize, a: u8, bb: u8, c: u8, d: u8| {
        let o = (row * 4 + ch) * 4;
        pat[o] = a;
        pat[o + 1] = bb;
        pat[o + 2] = c;
        pat[o + 3] = d;
    };
    put(&mut pat, 0, 0, 0x01, 0xac, 0x10, 0x00);
    put(&mut pat, 32, 0, 0x00, 0x00, 0x0c, 0x00);
    b.extend_from_slice(&pat);
    for i in 0..128 {
        b.push(if (i / 16) % 2 == 0 { 80u8 } else { 0u8.wrapping_sub(80) });
    }
    b
}

fn temp(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "modrender-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        name
    ))
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_modrender")).args(args).output().unwrap()
}

#[test]
fn usage_and_cannot_load_exit_codes() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: modrender"));

    let wav = temp("x.wav");
    let out = run(&["/nonexistent/nope.mod", wav.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "cannot load /nonexistent/nope.mod\n");
}

#[test]
fn renders_a_mod_to_a_wav_with_the_cpp_header() {
    let module = temp("t.mod");
    std::fs::write(&module, make_mod()).unwrap();
    let wav = temp("t.wav");
    let out = run(&[module.to_str().unwrap(), wav.to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with(&format!("{}: ", wav.display())), "{text}");
    assert!(text.trim_end().ends_with(" s"), "{text}");

    let b = std::fs::read(&wav).unwrap();
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(&b[8..12], b"WAVE");
    assert_eq!(&b[12..16], b"fmt ");
    assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize, b.len() - 8);
    assert_eq!(u16::from_le_bytes([b[20], b[21]]), 1); // PCM
    assert_eq!(u16::from_le_bytes([b[22], b[23]]), 2); // stereo
    assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 44100);
    assert_eq!(u16::from_le_bytes([b[34], b[35]]), 16);
    assert_eq!(&b[36..40], b"data");
    let data_len = u32::from_le_bytes([b[40], b[41], b[42], b[43]]) as usize;
    assert_eq!(data_len, b.len() - 44);
    assert!(data_len > 44100 * 2, "about a second of audio, got {data_len} bytes");
    // the printed duration is the sample count over the rate
    let secs: f64 = text.trim_end().trim_end_matches(" s").rsplit(": ").next().unwrap().parse().unwrap();
    assert!((secs - data_len as f64 / 2.0 / 2.0 / 44100.0).abs() < 0.01, "secs {secs}");
    let _ = std::fs::remove_file(&module);
    let _ = std::fs::remove_file(&wav);
}

#[test]
fn rate_and_interp_flags_are_accepted() {
    let module = temp("r.mod");
    std::fs::write(&module, make_mod()).unwrap();
    for interp in ["nearest", "linear", "spline"] {
        let wav = temp("r.wav");
        let out = run(&[
            module.to_str().unwrap(),
            wav.to_str().unwrap(),
            "--rate",
            "22050",
            "--mix",
            "80",
            "--interp",
            interp,
        ]);
        assert!(out.status.success(), "{interp}: {}", String::from_utf8_lossy(&out.stderr));
        let b = std::fs::read(&wav).unwrap();
        assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 22050);
        let _ = std::fs::remove_file(&wav);
    }
    let _ = std::fs::remove_file(&module);
}

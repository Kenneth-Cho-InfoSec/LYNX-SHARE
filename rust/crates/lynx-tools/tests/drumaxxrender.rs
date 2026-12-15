// Port of tools/drumaxxrender.cpp: usage (2), unusable state (1), interleaved stereo output, blk/note options.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_dsp_f::drumaxx::set_param;

const PARAM_COUNT: usize = 720;
const PAD_COUNT: usize = 16;

fn play_state() -> Vec<u8> {
    let size = 4 + 0x100 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 0x800 + PAD_COUNT;
    let mut s = Vec::with_capacity(8 + size);
    s.extend_from_slice(b"SSLF");
    s.extend_from_slice(&(size as u32).to_le_bytes());
    s.extend_from_slice(&0x444d5333u32.to_le_bytes());
    let mut n = [0u8; 0x100];
    n[..3].copy_from_slice(b"Kit");
    s.extend_from_slice(&n);
    for i in 0..PARAM_COUNT {
        s.extend_from_slice(&(i as f32).to_le_bytes());
    }
    s.resize(8 + size, 0);

    let set = |s: &mut Vec<u8>, pad: usize, j: i64, v: f32| set_param(s, (44 * pad) as i64 + j, v);
    for pad in 0..PAD_COUNT {
        set(&mut s, pad, 0, 0.0);
        set(&mut s, pad, 4, 0.0);
    }
    for (j, v) in [
        (0, 0.5),
        (1, 0.5),
        (2, 0.0),
        (4, 36.0),
        (7, 0.5),
        (8, 0.5),
        (9, 0.5),
        (11, 0.5),
        (12, 0.5),
        (13, 0.5),
        (14, 0.5),
        (15, 0.5),
        (16, 0.5),
        (17, 0.5),
        (20, 0.5),
        (21, 0.5),
        (22, 0.5),
    ] {
        set(&mut s, 0, j, v);
    }
    set_param(&mut s, 0x2c1, 0.5);
    set_param(&mut s, 0x2c3, 1.0);
    for b in 0..8 {
        set_param(&mut s, 0x2c4 + b, 0.5);
    }
    set_param(&mut s, 0x2cc, 1.0);
    set_param(&mut s, 0x2cd, 0.5);
    set_param(&mut s, 0x2ce, 0.5);
    s
}

fn temp(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "drumaxxrender-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        name
    ))
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_drumaxxrender"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn usage_and_unusable_state_exit_codes() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: drumaxxrender"));

    let f32out = temp("x.f32");
    let out = run(&["/nonexistent/state.bin", f32out.to_str().unwrap(), "100", "48000"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state not usable\n");
}

#[test]
fn renders_interleaved_stereo_and_options() {
    let state = temp("state.bin");
    std::fs::write(&state, play_state()).unwrap();
    let render = |extra: &[&str]| {
        let out_path = temp("o.f32");
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "4800", "48000"];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        let data = std::fs::read(&out_path).unwrap();
        let _ = std::fs::remove_file(&out_path);
        data
    };

    let base = render(&["note=0,36,1,1,0"]);
    assert_eq!(base.len(), 4800 * 8);
    assert!(base.chunks_exact(4).any(|c| c != [0, 0, 0, 0]), "not silence");
    assert!(
        base.chunks_exact(4)
            .all(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]).is_finite())
    );
    assert_ne!(base, render(&["note=100,36,1,1,0"]));
    assert_ne!(base, render(&["note=0,36,1,1,1200"]));
    assert_ne!(base, render(&["blk=128", "note=0,36,1,1,0"]));

    let _ = std::fs::remove_file(&state);
}

#[test]
fn c_numeric_prefixes_match_cpp() {
    // C atof/sscanf read the longest valid numeric prefix: "48000abc" is 48000 and a pitch
    // field ".5e1junk" is 5 (verified byte-for-byte against the C++ tool).
    let state = temp("state.bin");
    std::fs::write(&state, play_state()).unwrap();
    let run_args = |rate: &str, extra: &[&str]| {
        let out_path = temp("o.f32");
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "4800", rate];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let data = std::fs::read(&out_path).unwrap();
        let _ = std::fs::remove_file(&out_path);
        data
    };
    let base = run_args("48000", &["note=0,36,1,1,0"]);
    assert_eq!(base, run_args("48000abc", &["note=0,36,1,1,0"]));
    assert_eq!(
        run_args("48000", &["note=0,36,1,1,5"]),
        run_args("48000", &["note=0,36,1,1,.5e1junk"])
    );
    let _ = std::fs::remove_file(&state);
}

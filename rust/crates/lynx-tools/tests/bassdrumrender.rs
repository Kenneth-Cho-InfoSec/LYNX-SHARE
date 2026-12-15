// Port of tools/bassdrumrender.cpp: usage (2), unusable state/table (1), interleaved stereo output,
// blk/nonoise/note options, and byte parity with the C++ tool (build-cpp/bassdrumrender) when built.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lynx_dsp_f::bass_drum::{render_reference, RefNote};

fn make_state(noise: &str) -> Vec<u8> {
    // the synthetic state of lynx-dsp-f's bass_drum tests: SSLF, "1kiK", noise path, 23 params at 0x50C
    let mut s = vec![0u8; 0x50C + 23 * 4];
    s[..4].copy_from_slice(b"SSLF");
    s[8..12].copy_from_slice(&0x4b696b31i32.to_le_bytes());
    s[12 + 256..12 + 256 + noise.len()].copy_from_slice(noise.as_bytes());
    for i in 0..23 {
        s[0x50C + 4 * i..0x50C + 4 * i + 4].copy_from_slice(&0.5f32.to_le_bytes());
    }
    s
}

fn sine_table() -> Vec<f32> {
    (0..1024).map(|i| ((i as f64 / 1024.0) * std::f64::consts::TAU).sin() as f32).collect()
}

fn noise_samples() -> Vec<f32> {
    let mut v = Vec::with_capacity(3000);
    let mut s: u32 = 12345;
    for _ in 0..3000 {
        s = s.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
        v.push((((s >> 8) % 20001) as i32 - 10000) as f32 * 3.05175781e-05);
    }
    v
}

fn write_float_wav(path: &Path, samples: &[f32], rate: u32) {
    let mut b = Vec::new();
    let data_len = (samples.len() * 4) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for v in samples {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

fn temp(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "bassdrumrender-tools-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        name
    ))
}

/// A BassDrum folder: sounddata (the sine table) and Noise Samples/kick.wav; returns (folder, table, noise).
fn folder() -> (PathBuf, Vec<f32>, Vec<f32>) {
    let dir = temp("folder");
    std::fs::create_dir_all(dir.join("Noise Samples")).unwrap();
    let table = sine_table();
    write_float_wav(&dir.join("sounddata"), &table, 48000);
    let noise = noise_samples();
    write_float_wav(&dir.join("Noise Samples").join("kick.wav"), &noise, 48000);
    (dir, table, noise)
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bassdrumrender")).args(args).output().unwrap()
}

fn render(state: &Path, dir: &Path, length: &str, extra: &[&str]) -> (Vec<u8>, std::process::Output) {
    let out_path = temp("o.f32");
    let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), length, "48000", dir.to_str().unwrap()];
    args.extend_from_slice(extra);
    let out = run(&args);
    let data = std::fs::read(&out_path).unwrap_or_default();
    let _ = std::fs::remove_file(&out_path);
    (data, out)
}

fn fnv1a(values: &[f32]) -> String {
    let mut h: u64 = 1469598103934665603;
    for f in values {
        h ^= f.to_bits() as u64;
        h = h.wrapping_mul(1099511628211);
    }
    format!("{h:016x}")
}

#[test]
fn usage_and_unusable_exit_codes() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: bassdrumrender"));

    let (dir, _, _) = folder();
    let state = temp("state.bin");
    std::fs::write(&state, make_state("")).unwrap();
    let out_path = temp("x.f32");

    // length 0 is unusable, as in the C++ (renderReference returns {} for length <= 0)
    let out = run(&[state.to_str().unwrap(), out_path.to_str().unwrap(), "0", "48000", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state or table not usable\n");

    // no SSLF header
    let bad = temp("bad.bin");
    std::fs::write(&bad, vec![0u8; 4096]).unwrap();
    let out = run(&[bad.to_str().unwrap(), out_path.to_str().unwrap(), "100", "48000", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "state or table not usable\n");

    // missing sounddata in the folder
    let empty = temp("emptyfolder");
    std::fs::create_dir_all(&empty).unwrap();
    let out = run(&[state.to_str().unwrap(), out_path.to_str().unwrap(), "100", "48000", empty.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&bad);
}

#[test]
fn renders_golden_vector_and_matches_engine() {
    let (dir, table, _) = folder();
    let state = temp("state.bin");
    std::fs::write(&state, make_state("")).unwrap();

    let (data, out) = render(&state, &dir, "12000", &["note=0,60,1,1,0,0"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    assert_eq!(data.len(), 12000 * 8);

    // the dsp-f golden vector, captured from the C++ bassdrumrender with this input
    let values: Vec<f32> = data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    assert_eq!(fnv1a(&values), "52a287c92083bda5");

    // and byte-identical to the engine called directly with the same table
    let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
    let expected = render_reference(&make_state(""), &notes, 48000.0, 12000, &table, None, 512, true);
    let mut exp = Vec::with_capacity(expected.len() * 4);
    for v in &expected {
        exp.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(data, exp);

    // options reach the render: a late note and a pitch offset both change the output
    let (late, _) = render(&state, &dir, "12000", &["note=6000,60,1,1,0,0"]);
    assert_ne!(data, late);
    let (pitched, _) = render(&state, &dir, "12000", &["note=0,60,1,1,1200,0"]);
    assert_ne!(data, pitched);

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&state);
}

#[test]
fn noise_option_and_noise_sample() {
    let (dir, table, noise) = folder();
    let noisy = temp("noisy.bin");
    std::fs::write(&noisy, make_state("kick.wav")).unwrap();
    // note=start,key,initVol,finalVol,finalPan,pitchCents[,release]: the release is the seventh field
    let note = ["note=0,60,1,1,0,0,6000"];

    let (with, out) = render(&noisy, &dir, "12000", &note);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let (without, _) = render(&noisy, &dir, "12000", &["nonoise", note[0]]);

    // byte-identical to the engine driven with the folder's noise sample, and to its nonoise form
    let notes = [RefNote { start: 0, key: 60, release: 6000, ..Default::default() }];
    let exp = render_reference(&make_state("kick.wav"), &notes, 48000.0, 12000, &table, Some(&noise), 512, true);
    let mut expb = Vec::with_capacity(exp.len() * 4);
    for v in &exp {
        expb.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(with, expb);
    let exp2 = render_reference(&make_state("kick.wav"), &notes, 48000.0, 12000, &table, None, 512, false);
    let mut expb2 = Vec::with_capacity(exp2.len() * 4);
    for v in &exp2 {
        expb2.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(without, expb2);
    assert_ne!(with, without);

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&noisy);
}

#[test]
fn c_numeric_prefixes_match_cpp() {
    // C atof/sscanf read the longest valid numeric prefix: "48000abc" is 48000 and a pitch
    // field ".5e1junk" is 5 (verified byte-for-byte against the C++ tool).
    let (dir, _, _) = folder();
    let state = temp("state.bin");
    std::fs::write(&state, make_state("kick.wav")).unwrap();
    let run_args = |rate: &str, extra: &[&str]| {
        let out_path = temp("o.f32");
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "12000", rate, dir.to_str().unwrap()];
        args.extend_from_slice(extra);
        let out = run(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let data = std::fs::read(&out_path).unwrap();
        let _ = std::fs::remove_file(&out_path);
        data
    };
    let base = run_args("48000", &["note=0,60,1,1,0,6000"]);
    assert_eq!(base, run_args("48000abc", &["note=0,60,1,1,0,6000"]));
    assert_eq!(
        run_args("48000", &["note=0,60,1,1,5"]),
        run_args("48000", &["note=0,60,1,1,.5e1junk"])
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&state);
}

#[test]
fn output_matches_the_cpp_bassdrumrender() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let cpp = std::env::var_os("BASSDRUMRENDER_CPP")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("build-cpp/bassdrumrender"));
    if !cpp.exists() {
        eprintln!("skipped: {cpp:?} not built (scripts/build-oracles.sh)");
        return;
    }
    let (dir, _, _) = folder();
    let state = temp("state.bin");
    std::fs::write(&state, make_state("kick.wav")).unwrap();

    let run_cpp = |out_path: &Path, extra: &[&str]| {
        let mut args = vec![state.to_str().unwrap(), out_path.to_str().unwrap(), "12000", "48000", dir.to_str().unwrap()];
        args.extend_from_slice(extra);
        Command::new(&cpp).args(&args).output().unwrap()
    };

    for extra in [
        vec!["note=0,60,1,1,0,6000"],
        vec!["blk=128", "note=0,60,1,1,0,6000", "note=6000,64,0.6,0.8,0.4,25"],
        vec!["nonoise", "note=100,55,1.5,1,-0.3,0"],
    ] {
        let (rust_data, out) = render(&state, &dir, "12000", &extra);
        assert!(out.status.success(), "rust: {}", String::from_utf8_lossy(&out.stderr));
        let cpp_out = temp("cpp.f32");
        let co = run_cpp(&cpp_out, &extra);
        assert_eq!(co.status.code(), out.status.code(), "extra {extra:?}");
        assert_eq!(co.stdout, out.stdout, "extra {extra:?}");
        assert_eq!(co.stderr, out.stderr, "extra {extra:?}");
        let cpp_data = std::fs::read(&cpp_out).unwrap();
        let _ = std::fs::remove_file(&cpp_out);
        assert_eq!(rust_data.len(), cpp_data.len(), "extra {extra:?}");
        assert_eq!(rust_data, cpp_data, "extra {extra:?}");
    }

    // usage and unusable-state exit codes/messages match too
    for args in [vec![], vec!["/nonexistent/s.bin", "x.f32", "10", "48000", dir.to_str().unwrap()]] {
        let co = Command::new(&cpp).args(&args).output().unwrap();
        let ro = run(&args.iter().map(|s| *s).collect::<Vec<_>>());
        assert_eq!((co.status.code(), String::from_utf8_lossy(&co.stderr).into_owned()),
                   (ro.status.code(), String::from_utf8_lossy(&ro.stderr).into_owned()), "args {args:?}");
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&state);
}

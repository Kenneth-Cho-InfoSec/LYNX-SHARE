// Integration tests for the fxrender port (tools/fxrender.cpp).

use std::process::Command;

use lynx_tools_e::fxrender::{Audio, read_wav, write_wav};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fxrender")).args(args).output().unwrap()
}

fn temp_path(name: &str) -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("lynx_fxrender_test_{}_{}", std::process::id(), name));
    p
}

#[test]
fn usage_and_unknown_effect_exit_2() {
    let o = run(&[]);
    assert_eq!(o.status.code(), Some(2));
    let o2 = run(&["no-such-effect"]);
    assert_eq!(o2.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o2.stderr).contains("unknown effect"));
}

#[test]
fn list_and_dump_params() {
    let dump = temp_path("dump.txt");
    let dump_str = dump.to_string_lossy().to_string();
    let o = run(&["Stereo Shaper", "--set", "0=0.25", "--dump", &dump_str, "--list"]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("0\t"), "missing param 0 in --list:\n{out}");
    assert!(out.contains("0.250000"), "missing updated value in --list:\n{out}");

    // Also verify --dump without --list writes the parameter lines.
    let o2 = run(&["Stereo Shaper", "--set", "0=0.25", "--dump", &dump_str]);
    assert!(o2.status.success());
    let dumped = std::fs::read_to_string(&dump).unwrap();
    let _ = std::fs::remove_file(&dump);
    assert!(dumped.starts_with("0 0.25\n"), "unexpected dump:\n{dumped}");
}

#[test]
fn substitute_by_name_builds_the_slot() {
    let state = temp_path("sub_state.bin");
    std::fs::write(&state, b"").unwrap();
    let o = run(&["-", "--sub", "ValhallaVintageVerb", &state.to_string_lossy()]);
    let out = String::from_utf8_lossy(&o.stdout);
    let err = String::from_utf8_lossy(&o.stderr);
    let _ = std::fs::remove_file(&state);
    assert!(o.status.success(), "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("substitute "), "missing substitute line:\n{out}");
    assert!(out.contains("translated 0 parameters"), "unexpected translation:\n{out}");
}

#[test]
fn render_wav_through_registered_effect() {
    let in_path = temp_path("in.wav");
    let out_path = temp_path("out.wav");
    let input = Audio {
        rate: 48000,
        l: (0..256).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
        r: (0..256).map(|i| (i as f32 * 0.05).cos() * 0.5).collect(),
    };
    write_wav(&in_path, &input).unwrap();

    let o = run(&[
        "Fruity Chorus",
        "--block",
        "64",
        "--settle",
        "0.01",
        "--ticks",
        "960",
        "1",
        "--songpos",
        "0",
        "--settlesong",
        &in_path.to_string_lossy(),
        &out_path.to_string_lossy(),
    ]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("processed 256 samples -> "), "stdout:\n{stdout}");
    assert!(!stdout.contains("NON-FINITE"), "stdout:\n{stdout}");

    let rendered = read_wav(&out_path).expect("output wav readable");
    assert_eq!(rendered.rate, 48000);
    assert_eq!(rendered.l.len(), 256);
    assert!(rendered.l.iter().all(|x| x.is_finite()));
    assert!(rendered.r.iter().all(|x| x.is_finite()));

    let _ = std::fs::remove_file(&in_path);
    let _ = std::fs::remove_file(&out_path);
}

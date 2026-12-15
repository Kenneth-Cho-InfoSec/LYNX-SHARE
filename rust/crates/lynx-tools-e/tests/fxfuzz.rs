// Smoke test for the fxfuzz port: it runs the built-in effect registry cleanly
// (no non-finite output) on a small deterministic round.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fxfuzz")).args(args).output().unwrap()
}

#[test]
fn built_in_kinds_are_finite() {
    let o = run(&["--seed", "1", "--rounds", "0"]);
    let out = String::from_utf8_lossy(&o.stdout);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}\nstderr:\n{err}", o.status.code());
    assert!(out.contains("fxfuzz:"), "missing summary:\n{out}");
    assert!(out.contains("0 with non-finite output"), "non-finite output:\n{out}");
}

#[test]
fn unknown_only_kind_is_reported() {
    let o = run(&["--seed", "1", "--rounds", "0", "--only", "999999"]);
    let err = String::from_utf8_lossy(&o.stderr);
    let out = String::from_utf8_lossy(&o.stdout);
    // no kind fuzzed, but the tool still exits cleanly with a summary
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}\nstderr:\n{err}", o.status.code());
    assert!(err.contains("unavailable"), "missing unavailable message:\n{err}\n{out}");
}

#[test]
fn only_runs_just_the_selected_kind() {
    let kinds = lynx_tools_e::effect_registry::available_kinds();
    let selected = kinds[0];
    let other = kinds[1];
    let k = (selected as usize).to_string();
    let o = run(&["--seed", "1", "--rounds", "0", "--only", &k]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}", o.status.code());
    assert!(out.contains(&format!("kind {} ", selected as usize)), "missing selected kind:\n{out}");
    assert!(!out.contains(&format!("kind {} ", other as usize)), "ran an unselected kind:\n{out}");
}

#[test]
fn replay_without_params_is_ignored() {
    let kind = lynx_tools_e::effect_registry::available_kinds()[0];
    let k = (kind as usize).to_string();
    // the C++ loop needs all three arguments after --replay: kind, rate, params
    let o = run(&["--no-kinds", "--replay", &k, "48000"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}", o.status.code());
    assert!(out.contains("fxfuzz: 0 slots, 0 with non-finite output"), "replay ran:\n{out}");
}

#[test]
fn replay_unknown_kind_is_reported() {
    let o = run(&["--replay", "999999", "48000", ""]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "status: {:?}", o.status.code());
    assert!(err.contains("replay: kind 999999 unavailable"), "missing message:\n{err}");
}

#[test]
fn replay_ignores_out_of_range_and_malformed_params() {
    let kind = lynx_tools_e::effect_registry::available_kinds()[0];
    let k = (kind as usize).to_string();
    // indices outside the slot and tokens sscanf would reject leave the defaults alone
    let o = run(&["--replay", &k, "48000", "[999999]=nan [-1]=inf [abc]=2 [0]="]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}", o.status.code());
    assert!(out.contains("replay: 0 of 20 non-finite"), "unexpected result:\n{out}");
}

#[test]
fn empty_and_invalid_sources_are_skipped() {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("fxfuzz-src-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bad.fst"), b"not a preset").unwrap();
    std::fs::write(dir.join("bad.flp"), b"not a project").unwrap();
    std::fs::write(dir.join("ignored.txt"), b"[0]=1").unwrap();
    let d = dir.to_string_lossy().to_string();
    let o = run(&["--no-kinds", "--dir", &d]);
    let out = String::from_utf8_lossy(&o.stdout);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}", o.status.code());
    assert!(out.contains("0 effect presets, 0 projects"), "parsed an invalid source:\n{out}");
    assert!(out.contains("fxfuzz: 0 slots, 0 with non-finite output"), "unexpected summary:\n{out}");
}

#[test]
fn unknown_flags_and_missing_directory_are_ignored() {
    let o = run(&["--no-kinds", "--bogus", "--dir", "/nonexistent/fxfuzz", "--seed"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "status: {:?}\nstdout:\n{out}", o.status.code());
    assert!(out.contains("fxfuzz: 0 slots, 0 with non-finite output"), "unexpected summary:\n{out}");
}

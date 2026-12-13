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

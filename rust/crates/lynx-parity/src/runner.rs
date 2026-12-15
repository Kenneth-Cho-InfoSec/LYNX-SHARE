//! Runs the C++ oracle and the matching Rust tests, keeping both results side by side.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Captured result of one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandResult {
    /// Program that was run.
    pub program: String,
    /// Arguments passed to it.
    pub args: Vec<String>,
    /// Exit code, when the process exited normally.
    pub status: Option<i32>,
    /// Whether the exit status was success.
    pub success: bool,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error.
    pub stderr: String,
}

/// Both sides of one filtered run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    /// Filter passed to both suites.
    pub filter: String,
    /// C++ runner options behind `filter` (default for a legacy plain filter).
    pub options: RunnerOptions,
    /// Rust crate that was tested.
    pub crate_name: String,
    /// C++ reference run.
    pub oracle: CommandResult,
    /// Rust port run.
    pub rust: CommandResult,
}

/// Run `rust/scripts/oracle.sh <filter>`.
///
/// An empty filter runs the whole C++ suite.
pub fn run_oracle(script: &Path, filter: &str) -> io::Result<CommandResult> {
    let args = if filter.is_empty() { Vec::new() } else { vec![filter.to_owned()] };
    run_script(script, &args)
}

/// Run an oracle script with the full C++ runner argv (`runner_args`).
///
/// The script must forward its arguments (`"$@"`, as the test binary itself
/// does); `scripts/oracle.sh` joins all its arguments into one `--filter`
/// value, so only a plain single filter is passed through it (see
/// `run_and_store_with_options`).
pub fn run_oracle_options(
    script: &Path,
    options: &RunnerOptions,
) -> io::Result<CommandResult> {
    run_script(script, &runner_args(options))
}

fn run_script(script: &Path, args: &[String]) -> io::Result<CommandResult> {
    let direct = || {
        let mut command = Command::new(script);
        command.args(args);
        command
    };
    match retry_exec(direct) {
        // The checked-in script may not carry the executable bit; a bash script can
        // still be run through its interpreter.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => retry_exec(|| {
            let mut command = Command::new("bash");
            command.arg(script).args(args);
            command
        }),
        other => other,
    }
}

/// Retry the short "text file busy" race that happens when a script is executed
/// immediately after it was written (other threads may still hold the write fd).
fn retry_exec(mut build: impl FnMut() -> Command) -> io::Result<CommandResult> {
    let mut attempts = 0;
    loop {
        match capture(build()) {
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy && attempts < 5 =>
            {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

/// Run `cargo test -p <crate> <filter>` from the Rust workspace root.
pub fn run_cargo(rust_dir: &Path, crate_name: &str, filter: &str) -> io::Result<CommandResult> {
    let mut command = Command::new("cargo");
    command.current_dir(rust_dir).args(["test", "-p", crate_name, "--"]);
    if !filter.is_empty() {
        command.arg(filter);
    }
    capture(command)
}

/// Filter substring that no cargo test path can contain, used for an
/// empty C++ filter group: `std::any_of` over an empty group is false,
/// so `--filter ""` (or `--filter ,`, which `splitCommas` also makes
/// empty) selects no test at all in the C++ runner. Cargo has no
/// match-nothing filter, so this impossible substring stands in for it.
pub const NO_MATCH_FILTER: &str = "\u{1}lynx-parity:no-match";

/// The one substring `cargo test` can express for `options`: a single
/// filter group with a single part, or [`NO_MATCH_FILTER`] when a
/// filter group is empty (which matches nothing, as in the C++).
/// Anything else (`--exclude`, `--shard`, several groups) has no cargo
/// equivalent and runs the whole crate.
pub fn cargo_filter(options: &RunnerOptions) -> Option<String> {
    if options.filters.iter().any(|group| group.is_empty()) {
        return Some(NO_MATCH_FILTER.to_owned());
    }
    match options.filters.as_slice() {
        [group] => match group.as_slice() {
            [part] if !part.is_empty() => Some(part.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Plain single-filter options in the shape `scripts/oracle.sh` accepts:
/// one filter group, one non-empty part, everything else default.
fn legacy_filter(options: &RunnerOptions) -> Option<String> {
    let plain = options.excludes.is_empty()
        && options.shards <= 1
        && options.weights_file.is_empty()
        && options.times_file.is_empty()
        && options.folder.is_empty()
        && !options.list
        && options.times;
    // Deliberately not `cargo_filter`: an empty group must reach the
    // oracle as full runner argv (`--filter ""`), not as the sentinel
    // substring above, which is only a cargo-side stand-in.
    let part = match options.filters.as_slice() {
        [group] => match group.as_slice() {
            [part] if !part.is_empty() => Some(part.clone()),
            _ => None,
        },
        _ => None,
    };
    plain.then_some(part).flatten()
}

/// Run `cargo test -p <crate> -- <cargo_filter(options)>` when expressible.
pub fn run_cargo_options(
    rust_dir: &Path,
    crate_name: &str,
    options: &RunnerOptions,
) -> io::Result<CommandResult> {
    run_cargo(rust_dir, crate_name, cargo_filter(options).as_deref().unwrap_or(""))
}

fn capture(mut command: Command) -> io::Result<CommandResult> {
    let program = command.get_program().to_string_lossy().into_owned();
    let args = command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let output = command.output()?;
    Ok(CommandResult {
        program,
        args,
        status: output.status.code(),
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Run both suites and write their results under `out_dir`.
pub fn run_and_store(
    oracle_script: &Path,
    rust_dir: &Path,
    crate_name: &str,
    filter: &str,
    out_dir: &Path,
) -> io::Result<RunRecord> {
    let oracle = run_oracle(oracle_script, filter)?;
    let rust = run_cargo(rust_dir, crate_name, filter)?;
    let mut options = RunnerOptions::default();
    if !filter.is_empty() {
        options.filters = vec![vec![filter.to_owned()]];
    }
    let record = RunRecord {
        filter: filter.to_owned(),
        options,
        crate_name: crate_name.to_owned(),
        oracle,
        rust,
    };
    store(&record, out_dir)?;
    Ok(record)
}

/// Run both suites for `options` and write their results under `out_dir`.
///
/// A plain single filter keeps the legacy one-argument oracle call (the
/// shape `scripts/oracle.sh` accepts); richer options are passed as the
/// full C++ runner argv, which the oracle script must forward with `"$@"`.
pub fn run_and_store_with_options(
    oracle_script: &Path,
    rust_dir: &Path,
    crate_name: &str,
    options: &RunnerOptions,
    out_dir: &Path,
) -> io::Result<RunRecord> {
    let oracle = match legacy_filter(options) {
        Some(filter) => run_oracle(oracle_script, &filter)?,
        None => run_oracle_options(oracle_script, options)?,
    };
    let rust = run_cargo_options(rust_dir, crate_name, options)?;
    let record = RunRecord {
        filter: cargo_filter(options).unwrap_or_default(),
        options: options.clone(),
        crate_name: crate_name.to_owned(),
        oracle,
        rust,
    };
    store(&record, out_dir)?;
    Ok(record)
}

/// Write both outputs and the summary into `out_dir`.
///
/// When `record.options.times_file` is set, the C++ `--times` file is also
/// written (path as given, as the C++ runner does) from the per-test times
/// parsed out of the oracle output. Under `--no-times` the output carries
/// no per-test times, but the C++ runner still writes the file itself
/// (its `took` list is filled either way), so an existing file from the
/// oracle run is preserved instead of being overwritten with an empty
/// one; only when the oracle wrote nothing is the (empty) parsed form
/// written, as before.
pub fn store(record: &RunRecord, out_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(out_dir)?;
    fs::write(out_dir.join("oracle.stdout.txt"), &record.oracle.stdout)?;
    fs::write(out_dir.join("oracle.stderr.txt"), &record.oracle.stderr)?;
    fs::write(out_dir.join("rust.stdout.txt"), &record.rust.stdout)?;
    fs::write(out_dir.join("rust.stderr.txt"), &record.rust.stderr)?;
    fs::write(out_dir.join("summary.md"), summary(record))?;
    if !record.options.times_file.is_empty() {
        let parsed = parse_cpp_run_output(&record.oracle.stdout);
        let timings = test_timings(&parsed);
        let times_path = Path::new(&record.options.times_file);
        if !timings.is_empty() || !times_path.exists() {
            write_times_file(times_path, &timings)?;
        }
    }
    Ok(())
}

fn status_cell(result: &CommandResult) -> String {
    match result.status {
        Some(code) if result.success => format!("{code} (pass)"),
        Some(code) => format!("{code} (fail)"),
        None => "killed by a signal (fail)".to_owned(),
    }
}

/// One C++ test parsed from oracle output: its name line, the `FAILED` lines
/// under it (`tests/tests.cpp` CHECK) and its `  time <ms> ms` line.
#[derive(Clone, Debug, PartialEq)]
pub struct CppTestOutcome {
    pub name: String,
    pub failures: Vec<String>,
    pub time_ms: Option<f64>,
}

/// One test's wall time, as recorded for `--times` and the slowest list.
#[derive(Clone, Debug, PartialEq)]
pub struct TestTiming {
    pub name: String,
    pub time_ms: f64,
}

/// Parsed C++ oracle output (`tests/tests.cpp` main): per-test outcomes plus
/// the final `<n> checks, <m> failures` line, when present.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CppRunOutput {
    pub tests: Vec<CppTestOutcome>,
    pub checks: Option<usize>,
    pub failures: Option<usize>,
    /// Slowest-tests footer entries, in printed order.
    pub slowest: Vec<TestTiming>,
    /// Test count named by the slowest footer header.
    pub footer_tests: Option<usize>,
    /// Shard named by the slowest footer header, when sharded.
    pub footer_shard: Option<(usize, usize)>,
}

/// Parse C++ oracle output.
///
/// A test name is a lone identifier line; `FAILED ...` and `time ... ms`
/// lines belong to the preceding test. The slowest-tests footer and the
/// checks line carry spaces, so they never read as a test name.
pub fn parse_cpp_run_output(text: &str) -> CppRunOutput {
    let mut out = CppRunOutput::default();
    let mut in_slowest = false;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(message) = line.strip_prefix("FAILED ") {
            if let Some(test) = out.tests.last_mut() {
                test.failures.push(message.to_owned());
            }
        } else if let Some(ms) = line.strip_prefix("time ").and_then(|rest| rest.strip_suffix(" ms")) {
            if let Some(test) = out.tests.last_mut() {
                test.time_ms = ms.trim().parse().ok();
            }
        } else if let Some((checks, failures)) = parse_cpp_checks_line(line) {
            out.checks = Some(checks);
            out.failures = Some(failures);
            in_slowest = false;
        } else if let Some((count, shard)) = parse_slowest_header(line) {
            out.footer_tests = count;
            out.footer_shard = shard;
            in_slowest = true;
        } else if in_slowest {
            if let Some(timing) = parse_slowest_entry(line) {
                out.slowest.push(timing);
            }
        } else if is_test_name(line) {
            out.tests.push(CppTestOutcome {
                name: line.to_owned(),
                failures: Vec::new(),
                time_ms: None,
            });
        }
    }
    out
}

/// `12 tests in 3.4 s (shard 1/2); slowest:` -> count and optional shard.
fn parse_slowest_header(line: &str) -> Option<(Option<usize>, Option<(usize, usize)>)> {
    let header = line.strip_suffix("; slowest:")?;
    if !header.contains(" tests in ") {
        return None;
    }
    let count = header.split_whitespace().next().and_then(|n| n.parse().ok());
    let shard = header
        .split("(shard ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|spec| {
            let (i, n) = spec.split_once('/')?;
            Some((i.trim().parse().ok()?, n.trim().parse().ok()?))
        });
    Some((count, shard))
}

/// `  1.5 s  some_test` (already trimmed) -> timing in ms.
fn parse_slowest_entry(line: &str) -> Option<TestTiming> {
    let mut parts = line.split_whitespace();
    let seconds: f64 = parts.next()?.parse().ok()?;
    if parts.next()? != "s" {
        return None;
    }
    let name = parts.collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(TestTiming { name, time_ms: seconds * 1000.0 })
}

/// Timings of the tests that printed a `time` line, in run order. (The C++
/// runner times every test even with `--no-times`; those times are not
/// recoverable from its output.)
pub fn test_timings(output: &CppRunOutput) -> Vec<TestTiming> {
    output
        .tests
        .iter()
        .filter_map(|test| {
            test.time_ms.map(|time_ms| TestTiming { name: test.name.clone(), time_ms })
        })
        .collect()
}

/// The `--times` file body: `<name> <llround(ms)>\n` per test, in run order.
pub fn format_times_file(timings: &[TestTiming]) -> String {
    let mut out = String::new();
    for timing in timings {
        out.push_str(&format!("{} {}\n", timing.name, timing.time_ms.round() as i64));
    }
    out
}

/// Write the `--times` file exactly as the C++ runner does.
pub fn write_times_file(path: &Path, timings: &[TestTiming]) -> io::Result<()> {
    fs::write(path, format_times_file(timings))
}

/// The per-test output of the C++ runner's `main` loop, as printed to
/// stdout: each test name on its own line, its `  FAILED ...` lines, and
/// (with `options.times`) its `  time <ms> ms` line at `%.0f` precision,
/// then the slowest-tests footer and the `<n> checks, <m> failures`
/// line. This is the inverse of [`parse_cpp_run_output`] for outcomes
/// whose times are integral; note the time line rounds half-to-even
/// (`%.0f`), unlike the `--times` file's `llround` (see
/// [`format_times_file`]).
pub fn format_cpp_run_output(
    tests: &[CppTestOutcome],
    checks: usize,
    failures: usize,
    options: &RunnerOptions,
) -> String {
    let mut out = String::new();
    for test in tests {
        out.push_str(&test.name);
        out.push('\n');
        for failure in &test.failures {
            out.push_str(&format!("  FAILED {failure}\n"));
        }
        if options.times {
            if let Some(ms) = test.time_ms {
                out.push_str(&format!("  time {ms:.0} ms\n"));
            }
        }
    }
    let timings: Vec<TestTiming> = tests
        .iter()
        .filter_map(|test| {
            test.time_ms.map(|time_ms| TestTiming { name: test.name.clone(), time_ms })
        })
        .collect();
    out.push_str(&format_slowest_footer(&timings, options));
    out.push_str(&format!("\n{checks} checks, {failures} failures\n"));
    out
}

/// The slowest-tests footer, as `tests/tests.cpp` prints it: nothing unless
/// `options.times` and more than one timing; at most 15 entries, slowest
/// first (ties keep run order), shard suffix only when sharded.
pub fn format_slowest_footer(timings: &[TestTiming], options: &RunnerOptions) -> String {
    if !options.times || timings.len() <= 1 {
        return String::new();
    }
    let total_ms: f64 = timings.iter().map(|timing| timing.time_ms).sum();
    let mut slow = timings.to_vec();
    slow.sort_by(|a, b| b.time_ms.partial_cmp(&a.time_ms).unwrap_or(std::cmp::Ordering::Equal));
    slow.truncate(15);
    let shard = if options.shards > 1 {
        format!(" (shard {}/{})", options.shard + 1, options.shards)
    } else {
        String::new()
    };
    let mut out = format!("\n  {} tests in {:.1} s{}; slowest:\n", timings.len(), total_ms / 1000.0, shard);
    for timing in &slow {
        out.push_str(&format!("  {:8.1} s  {}\n", timing.time_ms / 1000.0, timing.name));
    }
    out
}

fn parse_cpp_checks_line(line: &str) -> Option<(usize, usize)> {
    let (checks, rest) = line.split_once(" checks, ")?;
    let failures = rest.strip_suffix(" failures")?;
    Some((checks.trim().parse().ok()?, failures.trim().parse().ok()?))
}

fn is_test_name(line: &str) -> bool {
    !line.is_empty()
        && line
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && line.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

/// Outcome of one Rust test in `cargo test` output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustTestStatus {
    Passed,
    Failed,
    Ignored,
}

/// Parsed Rust output: per-test statuses plus the summed `test result:` lines
/// (a crate run has one per test binary).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RustRunOutput {
    pub results: Vec<(String, RustTestStatus)>,
    pub passed: Option<usize>,
    pub failed: Option<usize>,
    pub ignored: Option<usize>,
}

/// Parse `cargo test` output lines of the form `test <path> ... ok|FAILED|ignored`.
pub fn parse_rust_run_output(text: &str) -> RustRunOutput {
    let mut out = RustRunOutput::default();
    let count = |slot: &mut Option<usize>, value: usize| {
        *slot = Some(slot.unwrap_or(0) + value);
    };
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("test ") {
            if let Some((path, status)) = rest.split_once(" ... ") {
                let status = match status.trim() {
                    "ok" => Some(RustTestStatus::Passed),
                    "FAILED" => Some(RustTestStatus::Failed),
                    "ignored" => Some(RustTestStatus::Ignored),
                    _ => None,
                };
                if let Some(status) = status {
                    out.results.push((path.trim().to_owned(), status));
                }
                continue;
            }
        }
        if line.starts_with("test result:") {
            if let Some(value) = result_count(line, " passed;") {
                count(&mut out.passed, value);
            }
            if let Some(value) = result_count(line, " failed;") {
                count(&mut out.failed, value);
            }
            if let Some(value) = result_count(line, " ignored;") {
                count(&mut out.ignored, value);
            }
        }
    }
    out
}

fn result_count(line: &str, key: &str) -> Option<usize> {
    let at = line.find(key)?;
    let digits: String = line[..at].chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    digits.chars().rev().collect::<String>().parse().ok()
}

/// Options of the C++ test runner (`tests/tests.cpp` `RunnerOptions`):
/// they choose WHICH tests run, never what a test checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerOptions {
    pub list: bool,
    pub times: bool,
    /// Each filter group must match: a test name contains one of its parts.
    pub filters: Vec<Vec<String>>,
    /// A test whose name contains any of these is skipped.
    pub excludes: Vec<String>,
    /// Zero-based shard index, as in the C++ (`shard = k - 1`).
    pub shard: usize,
    pub shards: usize,
    pub weights_file: String,
    pub times_file: String,
    /// Positional FL Data folder argument, when given.
    pub folder: String,
}

impl Default for RunnerOptions {
    fn default() -> Self {
        Self {
            list: false,
            times: true,
            filters: Vec::new(),
            excludes: Vec::new(),
            shard: 0,
            shards: 1,
            weights_file: String::new(),
            times_file: String::new(),
            folder: String::new(),
        }
    }
}

impl RunnerOptions {
    fn new() -> Self {
        Self::default()
    }
}

/// C++ `splitCommas`: comma-separated parts, empty segments dropped.
pub fn split_commas(text: &str) -> Vec<String> {
    text.split(',').filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

/// Port of `parseRunnerOptions` (error strings match the C++ `fprintf`s,
/// without the trailing newline). `lynx_test` is the `LYNX_TEST` environment
/// value: when set, it is appended as one more filter group.
pub fn parse_runner_options(
    args: &[String],
    lynx_test: Option<&str>,
) -> Result<RunnerOptions, String> {
    let mut options = RunnerOptions::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("lynx_tests: {arg} needs a value"))
        };
        match arg.as_str() {
            "--list" => options.list = true,
            "--no-times" => options.times = false,
            "--filter" => options.filters.push(split_commas(&value(&mut i)?)),
            "--exclude" => options.excludes.extend(split_commas(&value(&mut i)?)),
            "--weights" => options.weights_file = value(&mut i)?,
            "--times" => options.times_file = value(&mut i)?,
            "--shard" => {
                let spec = value(&mut i)?;
                let (one_based, total) = parse_shard_spec(&spec).ok_or_else(|| {
                    format!("lynx_tests: --shard wants i/n with 1 <= i <= n, not {spec}")
                })?;
                options.shard = one_based - 1;
                options.shards = total;
            }
            _ if arg.len() > 2 && arg.starts_with("--") => {
                return Err(format!("lynx_tests: unknown option {arg}"));
            }
            _ => options.folder = arg.clone(),
        }
        i += 1;
    }
    if let Some(only) = lynx_test {
        options.filters.push(vec![only.to_owned()]);
    }
    Ok(options)
}

/// The argv for `options`, inverse of `parse_runner_options` (up to the
/// positional folder moving first): parsing it gives the same options.
pub fn runner_args(options: &RunnerOptions) -> Vec<String> {
    let mut args = Vec::new();
    if !options.folder.is_empty() {
        args.push(options.folder.clone());
    }
    if options.list {
        args.push("--list".to_owned());
    }
    for group in &options.filters {
        args.push("--filter".to_owned());
        args.push(group.join(","));
    }
    if !options.excludes.is_empty() {
        args.push("--exclude".to_owned());
        args.push(options.excludes.join(","));
    }
    if options.shards > 1 {
        args.push("--shard".to_owned());
        args.push(format!("{}/{}", options.shard + 1, options.shards));
    }
    if !options.weights_file.is_empty() {
        args.push("--weights".to_owned());
        args.push(options.weights_file.clone());
    }
    if !options.times_file.is_empty() {
        args.push("--times".to_owned());
        args.push(options.times_file.clone());
    }
    if !options.times {
        args.push("--no-times".to_owned());
    }
    args
}

/// `i/n` with `1 <= i <= n`, exactly as the C++ `sscanf(spec, "%d/%d%c")`
/// reads it (the C++ rejects unless `sscanf` returns exactly 2):
///
/// * each `%d` skips leading whitespace and accepts a sign, so `" 1/2"`,
///   `"1/ 2"` and `"+1/+2"` pass;
/// * the literal `/` must match the very next character, so `"1 /2"` fails
///   (verified against libc `sscanf`);
/// * the trailing `%c` consumes any remaining character, whitespace
///   included, so `"1/2 "`, `"1/2x"` and `"1/2/3"` all fail.
///
/// `%d` overflow is undefined in C; the value is kept modulo 2^32 and
/// reinterpreted as the `i32` the C++ stores, matching glibc `sscanf` for
/// inputs up to 64 bits (`4294967297/2` reads as shard 1 there too).
/// Returns `(i, n)`.
fn parse_shard_spec(spec: &str) -> Option<(usize, usize)> {
    let bytes = spec.as_bytes();
    let mut pos = 0;
    let first = parse_sscanf_int(bytes, &mut pos)?;
    if bytes.get(pos) != Some(&b'/') {
        return None;
    }
    pos += 1;
    let total = parse_sscanf_int(bytes, &mut pos)?;
    if pos != bytes.len() {
        return None; // (%c would have consumed the trailing character)
    }
    (total >= 1 && first >= 1 && first <= total)
        .then_some((first as usize, total as usize))
}

/// One `%d` conversion at `pos`: skip C whitespace, read an optional sign
/// and at least one digit. The magnitude accumulates with saturation and
/// is truncated to `i32`, as a `%d` store does.
fn parse_sscanf_int(bytes: &[u8], pos: &mut usize) -> Option<i32> {
    while bytes.get(*pos).is_some_and(|b| b.is_ascii_whitespace()) {
        *pos += 1;
    }
    let negative = match bytes.get(*pos) {
        Some(b'-') => {
            *pos += 1;
            true
        }
        Some(b'+') => {
            *pos += 1;
            false
        }
        _ => false,
    };
    let mut magnitude: u64 = 0;
    let mut seen_digit = false;
    while let Some(byte @ b'0'..=b'9') = bytes.get(*pos) {
        seen_digit = true;
        magnitude = magnitude
            .saturating_mul(10)
            .saturating_add(u64::from(byte - b'0'));
        *pos += 1;
    }
    if !seen_digit {
        return None;
    }
    let bits = if negative { magnitude.wrapping_neg() } else { magnitude };
    Some(bits as u32 as i32)
}

/// Names selected by the filters/excludes, in registry order:
/// every filter group must have a substring hit, no exclude may hit.
pub fn select_test_indices(names: &[&str], options: &RunnerOptions) -> Vec<usize> {
    names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            options.filters.iter().all(|group| group.iter().any(|part| name.contains(part)))
                && !options.excludes.iter().any(|part| name.contains(part))
        })
        .map(|(index, _)| index)
        .collect()
}

/// `<name> <ms>` lines (`--times` output), read exactly like the C++
/// `while (in >> name >> ms) weight[name] = ms;` loop in `shardOf`:
///
/// * later lines overwrite earlier ones and a trailing unpaired name is
///   dropped;
/// * the first failed `>> ms` extraction ends the loop: that name is not
///   inserted and nothing after it is read (`a 10 b xyz c 5` keeps only
///   `a`);
/// * `>> double` consumes the longest numeric prefix and leaves the rest
///   in the stream, so `12abc` reads as `12` with `abc` the next name
///   (and `0x10` as `0` with `x10` the next name);
/// * an exponent with no digits (`1e`, `1e+`) fails the whole extraction
///   rather than leaving the `e` behind, as does a finite literal that
///   overflows `f64` (`1e999`); underflow to zero (`1e-999`) is fine;
/// * `inf`/`nan` words fail the extraction in libstdc++'s `num_get`.
pub fn parse_weights(text: &str) -> std::collections::BTreeMap<String, f64> {
    let bytes = text.as_bytes();
    let mut pos = 0;
    let mut weights = std::collections::BTreeMap::new();
    loop {
        skip_c_space(bytes, &mut pos);
        let name_start = pos;
        while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if name_start == pos {
            break;
        }
        let name = &text[name_start..pos];
        skip_c_space(bytes, &mut pos);
        let Some(ms) = scan_stream_double(bytes, &mut pos) else {
            break;
        };
        weights.insert(name.to_owned(), ms);
    }
    weights
}

/// Read a `--weights` file the way `shardOf` does: the `ifstream` is
/// opened inside `shardOf`, so a file that cannot be read at all (the
/// common case: no `--weights` file was ever written) leaves the weight
/// map empty and sharding falls back to index modulo shards. A readable
/// file goes through [`parse_weights`].
pub fn read_weights_file(
    path: &Path,
) -> std::collections::BTreeMap<String, f64> {
    match fs::read(path) {
        Ok(bytes) => parse_weights(&String::from_utf8_lossy(&bytes)),
        Err(_) => std::collections::BTreeMap::new(),
    }
}

fn skip_c_space(bytes: &[u8], pos: &mut usize) {
    while bytes.get(*pos).is_some_and(|b| b.is_ascii_whitespace()) {
        *pos += 1;
    }
}

/// One `>> double` extraction at `pos`, in the `num_get` shape the weights
/// loop relies on: an optional sign, mantissa digits with at most one dot
/// (at least one digit overall), and an optional exponent that must carry
/// digits. On failure `pos` is left wherever the scan stopped; the caller
/// treats any failure as the end of the stream. Only the consumed prefix
/// is parsed, so a finite literal that overflows `f64` fails (the C++
/// extraction sets `failbit`), while underflow to zero succeeds.
fn scan_stream_double(bytes: &[u8], pos: &mut usize) -> Option<f64> {
    let start = *pos;
    if matches!(bytes.get(*pos), Some(b'-' | b'+')) {
        *pos += 1;
    }
    let mut digits = 0;
    while bytes.get(*pos).is_some_and(|b| b.is_ascii_digit()) {
        *pos += 1;
        digits += 1;
    }
    if bytes.get(*pos) == Some(&b'.') {
        *pos += 1;
        while bytes.get(*pos).is_some_and(|b| b.is_ascii_digit()) {
            *pos += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(*pos), Some(b'e' | b'E')) {
        let mut next = *pos + 1;
        if matches!(bytes.get(next), Some(b'-' | b'+')) {
            next += 1;
        }
        let exponent_start = next;
        while bytes.get(next).is_some_and(|b| b.is_ascii_digit()) {
            next += 1;
        }
        if next == exponent_start {
            return None; // (a bare exponent fails the whole extraction)
        }
        *pos = next;
    }
    let prefix = std::str::from_utf8(&bytes[start..*pos]).ok()?;
    let value: f64 = prefix.parse().ok()?;
    if value.is_infinite() {
        return None; // (finite digits, out of `f64` range: `failbit` set)
    }
    Some(value)
}

/// Port of `shardOf`: indices into `names` (the selected list) belonging to
/// `options.shard`, in registry order. Without weights test `k` goes to
/// `k % shards`; with weights, longest first onto the least loaded shard
/// (ties: lower index), unknown tests weighing 50 ms.
pub fn shard_of(
    names: &[&str],
    options: &RunnerOptions,
    weights: &std::collections::BTreeMap<String, f64>,
) -> Vec<usize> {
    if options.shards <= 1 {
        return (0..names.len()).collect();
    }
    let mut owner = vec![0usize; names.len()];
    if weights.is_empty() {
        for (k, slot) in owner.iter_mut().enumerate() {
            *slot = k % options.shards;
        }
    } else {
        let weight = |k: usize| weights.get(names[k]).copied().unwrap_or(50.0);
        let mut order: Vec<usize> = (0..names.len()).collect();
        order.sort_by(|&a, &b| weight(b).partial_cmp(&weight(a)).unwrap_or(std::cmp::Ordering::Equal));
        let mut load = vec![0.0f64; options.shards];
        for k in order {
            let slot = load
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(slot, _)| slot)
                .unwrap_or(0);
            owner[k] = slot;
            load[slot] += weight(k);
        }
    }
    (0..names.len()).filter(|&k| owner[k] == options.shard).collect()
}

/// The `--list` output for `names`: one test name per line, exactly as
/// the C++ runner prints the selected shard (`printf("%s\n", name)`).
pub fn format_list_output(names: &[&str]) -> String {
    let mut out = String::new();
    for name in names {
        out.push_str(name);
        out.push('\n');
    }
    out
}

/// Selected test names for one shard, in registry order.
pub fn selected_tests<'a>(
    names: &[&'a str],
    options: &RunnerOptions,
    weights: &std::collections::BTreeMap<String, f64>,
) -> Vec<&'a str> {
    let selected = select_test_indices(names, options);
    let selected_names: Vec<&str> = selected.iter().map(|&k| names[k]).collect();
    shard_of(&selected_names, options, weights)
        .into_iter()
        .map(|k| selected_names[k])
        .collect()
}

/// Markdown summary of a run.
pub fn summary(record: &RunRecord) -> String {
    let mut out = String::from("# Parity run\n\n");
    out.push_str(&format!("- filter: `{}`\n", record.filter));
    if record.options != RunnerOptions::default() {
        out.push_str(&format!("- runner options: `{}`\n", runner_args(&record.options).join(" ")));
    }
    out.push_str(&format!("- Rust crate: `{}`\n\n", record.crate_name));
    out.push_str("| suite | command | exit |\n| --- | --- | --- |\n");
    out.push_str(&format!(
        "| C++ oracle | `{} {}` | {} |\n",
        record.oracle.program,
        record.oracle.args.join(" "),
        status_cell(&record.oracle)
    ));
    out.push_str(&format!(
        "| Rust port | `{} {}` | {} |\n\n",
        record.rust.program,
        record.rust.args.join(" "),
        status_cell(&record.rust)
    ));
    let cpp = parse_cpp_run_output(&record.oracle.stdout);
    let opt = |value: Option<usize>| value.map_or("?".to_owned(), |n| n.to_string());
    out.push_str(&format!(
        "- C++ oracle parsed: {} tests, {} checks, {} failures\n",
        cpp.tests.len(),
        opt(cpp.checks),
        opt(cpp.failures)
    ));
    let rust = parse_rust_run_output(&record.rust.stdout);
    out.push_str(&format!(
        "- Rust port parsed: {} tests, {} passed, {} failed, {} ignored\n",
        rust.results.len(),
        opt(rust.passed),
        opt(rust.failed),
        opt(rust.ignored)
    ));
    out.push_str(&format_slowest_footer(&test_timings(&cpp), &record.options));
    out
}

/// Default output directory name under the workspace root.
pub fn default_output_dir(rust_dir: &Path) -> PathBuf {
    rust_dir.join("parity-logs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "lynx-parity-runner-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn result(program: &str, success: bool, status: i32) -> CommandResult {
        CommandResult {
            program: program.into(),
            args: vec!["x".into()],
            status: Some(status),
            success,
            stdout: "out".into(),
            stderr: "err".into(),
        }
    }

    #[test]
    fn stores_both_sides_side_by_side() {
        let dir = TempDir::new();
        let record = RunRecord {
            filter: "adr".into(),
            options: RunnerOptions::default(),
            crate_name: "lynx-core".into(),
            oracle: result("./oracle.sh", true, 0),
            rust: result("cargo", false, 101),
        };
        store(&record, dir.path()).unwrap();
        for name in [
            "oracle.stdout.txt",
            "oracle.stderr.txt",
            "rust.stdout.txt",
            "rust.stderr.txt",
            "summary.md",
        ] {
            assert!(dir.path().join(name).is_file(), "{name} missing");
        }
        let summary = fs::read_to_string(dir.path().join("summary.md")).unwrap();
        assert!(summary.contains("C++ oracle"));
        assert!(summary.contains("0 (pass)"));
        assert!(summary.contains("101 (fail)"));
    }

    #[test]
    fn summary_lists_commands_and_filter() {
        let record = RunRecord {
            filter: "send_and_curve".into(),
            options: RunnerOptions::default(),
            crate_name: "lynx-core".into(),
            oracle: result("./oracle.sh", true, 0),
            rust: result("cargo", true, 0),
        };
        let text = summary(&record);
        assert!(text.contains("send_and_curve"));
        assert!(text.contains("lynx-core"));
        assert!(text.contains("`./oracle.sh x`"));
        assert!(text.contains("`cargo x`"));
    }

    #[cfg(unix)]
    #[test]
    fn runs_the_oracle_and_captures_output() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let script = dir.path().join("oracle.sh");
        fs::write(&script, "#!/bin/sh\necho \"filter=$1\"\nexit 3\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let result = run_oracle(&script, "adr_").unwrap();
        assert_eq!(result.status, Some(3));
        assert!(!result.success);
        assert_eq!(result.stdout.trim(), "filter=adr_");
    }

    #[cfg(unix)]
    #[test]
    fn empty_filter_passes_no_argument() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let script = dir.path().join("oracle.sh");
        fs::write(&script, "#!/bin/sh\necho \"argc=$#\"\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let result = run_oracle(&script, "").unwrap();
        assert_eq!(result.stdout.trim(), "argc=0");
    }

    // Fixtures follow the C++ harness output (LYNX-SHARE/tests/tests.cpp):
    // a name line, its `FAILED file:line: cond` lines, `  time <ms> ms`, then
    // the slowest footer and `<n> checks, <m> failures`. Test names are the
    // cases in tests/Gap169kTests.inc and tests/Gap190ogTests.inc.
    #[test]
    fn cpp_run_parses_gap169k_picker_selection_like_fl_output() {
        let text = "\
gap169k_picker_selection_like_fl\n\
  FAILED tests/Gap169kTests.inc:42: s.items == std::vector<int> ({ 1, 2, 3, 4 })\n\
  time 12 ms\n\
gap190og_crop_clip_keeps_only_the_loop\n\
  time 3 ms\n\
\n\
  2 tests in 0.0 s; slowest:\n\
     0.0 s  gap169k_picker_selection_like_fl\n\
     0.0 s  gap190og_crop_clip_keeps_only_the_loop\n\
\n\
123 checks, 1 failures\n";
        let parsed = parse_cpp_run_output(text);
        assert_eq!(parsed.tests.len(), 2, "slowest footer lines are not tests");
        assert_eq!(parsed.tests[0].name, "gap169k_picker_selection_like_fl");
        assert_eq!(parsed.tests[0].time_ms, Some(12.0));
        assert_eq!(parsed.tests[0].failures.len(), 1);
        assert!(parsed.tests[0].failures[0].contains("Gap169kTests.inc:42"));
        assert_eq!(parsed.tests[1].name, "gap190og_crop_clip_keeps_only_the_loop");
        assert_eq!(parsed.tests[1].time_ms, Some(3.0));
        assert!(parsed.tests[1].failures.is_empty());
        assert_eq!(parsed.checks, Some(123));
        assert_eq!(parsed.failures, Some(1));
        assert_eq!(parsed.footer_tests, Some(2));
        assert_eq!(parsed.footer_shard, None);
        assert_eq!(
            parsed.slowest,
            [
                TestTiming { name: "gap169k_picker_selection_like_fl".into(), time_ms: 0.0 },
                TestTiming { name: "gap190og_crop_clip_keeps_only_the_loop".into(), time_ms: 0.0 },
            ]
        );
    }

    #[test]
    fn cpp_run_output_without_a_footer_has_no_checks() {
        let parsed = parse_cpp_run_output("some_test\n  time 1 ms\n");
        assert_eq!(parsed.tests.len(), 1);
        assert_eq!(parsed.checks, None);
        assert_eq!(parsed.failures, None);
        assert!(parse_cpp_run_output("").tests.is_empty());
    }

    #[test]
    fn rust_run_parses_statuses_and_sums_result_lines() {
        let text = "\
running 3 tests\n\
test picker_selection_like_fl ... ok\n\
test crop_clip_keeps_only_the_loop ... FAILED\n\
test ignored_case ... ignored\n\
test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\
running 1 test\n\
test runner::tests::stores_both_sides_side_by_side ... ok\n\
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n";
        let parsed = parse_rust_run_output(text);
        assert_eq!(
            parsed.results,
            [
                ("picker_selection_like_fl".to_owned(), RustTestStatus::Passed),
                ("crop_clip_keeps_only_the_loop".to_owned(), RustTestStatus::Failed),
                ("ignored_case".to_owned(), RustTestStatus::Ignored),
                (
                    "runner::tests::stores_both_sides_side_by_side".to_owned(),
                    RustTestStatus::Passed
                ),
            ]
        );
        assert_eq!(parsed.passed, Some(2));
        assert_eq!(parsed.failed, Some(1));
        assert_eq!(parsed.ignored, Some(1));
    }

    #[test]
    fn summary_includes_parsed_counts() {
        let mut record = RunRecord {
            filter: "gap169k".into(),
            options: RunnerOptions::default(),
            crate_name: "lynx-parity".into(),
            oracle: result("./oracle.sh", false, 1),
            rust: result("cargo", true, 0),
        };
        record.oracle.stdout =
            "gap169k_picker_selection_like_fl\n  time 12 ms\n\n7 checks, 0 failures\n".into();
        record.rust.stdout = "test a::b ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n".into();
        let text = summary(&record);
        assert!(text.contains("C++ oracle parsed: 1 tests, 7 checks, 0 failures"), "{text}");
        assert!(text.contains("Rust port parsed: 1 tests, 1 passed, 0 failed, 0 ignored"), "{text}");
    }

    // Selection fixtures follow tests/tests.cpp (splitCommas,
    // parseRunnerOptions, shardOf) over names from tests/Gap169kTests.inc,
    // tests/Gap190ogTests.inc and tests/Gaps190kfTests.inc.
    fn cli_args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn split_commas_drops_empty_segments() {
        assert_eq!(split_commas("a,,b,"), ["a", "b"]);
        assert_eq!(split_commas(""), Vec::<String>::new());
        assert_eq!(split_commas("one"), ["one"]);
        assert_eq!(split_commas(",,"), Vec::<String>::new());
    }

    #[test]
    fn runner_options_parse_filter_exclude_shard_and_weights() {
        let options = parse_runner_options(
            &cli_args(&[
                "some/flp/folder",
                "--filter",
                "picker,clip",
                "--filter",
                "fl",
                "--exclude",
                "tiles,race",
                "--shard",
                "2/3",
                "--weights",
                "weights.txt",
                "--times",
                "times.txt",
                "--no-times",
            ]),
            Some("gap169k"),
        )
        .unwrap();
        assert_eq!(options.folder, "some/flp/folder");
        assert_eq!(
            options.filters,
            [vec!["picker".to_owned(), "clip".to_owned()], vec!["fl".to_owned()], vec!["gap169k".to_owned()]]
        );
        assert_eq!(options.excludes, ["tiles", "race"]);
        assert_eq!((options.shard, options.shards), (1, 3), "C++ stores shard = i - 1");
        assert_eq!(options.weights_file, "weights.txt");
        assert_eq!(options.times_file, "times.txt");
        assert!(!options.times);
        assert!(!options.list);
    }

    #[test]
    fn runner_options_errors_match_the_cpp_messages() {
        assert_eq!(
            parse_runner_options(&cli_args(&["--bogus"]), None),
            Err("lynx_tests: unknown option --bogus".to_owned())
        );
        assert_eq!(
            parse_runner_options(&cli_args(&["--filter"]), None),
            Err("lynx_tests: --filter needs a value".to_owned())
        );
        for spec in ["0/3", "4/3", "1/0", "1/2x", "abc", "1-2", "1/"] {
            assert_eq!(
                parse_runner_options(&cli_args(&["--shard", spec]), None),
                Err(format!("lynx_tests: --shard wants i/n with 1 <= i <= n, not {spec}")),
                "{spec}"
            );
        }
        let options = parse_runner_options(&cli_args(&["--shard", "3/3"]), None).unwrap();
        assert_eq!((options.shard, options.shards), (2, 3));
        // The C++ `sscanf("%d/%d%c")` shape: each `%d` skips leading
        // whitespace and takes a sign, the `/` must follow immediately,
        // and any trailing character (the `%c`) sinks the parse.
        for (spec, want) in [(" 1/2", (0, 2)), ("1/ 2", (0, 2)), ("+1/+2", (0, 2)), ("01/02", (0, 2))] {
            let options = parse_runner_options(&cli_args(&["--shard", spec]), None).unwrap();
            assert_eq!((options.shard, options.shards), want, "{spec}");
        }
        for spec in ["1 /2", "1/2 ", "1/2/3", " /2", "1/"] {
            assert_eq!(
                parse_runner_options(&cli_args(&["--shard", spec]), None),
                Err(format!("lynx_tests: --shard wants i/n with 1 <= i <= n, not {spec}")),
                "{spec}"
            );
        }
    }

    #[test]
    fn selection_requires_every_filter_group_and_no_exclude() {
        let names = [
            "gap169k_picker_selection_like_fl",
            "gap169k_picker_tiles_fit",
            "gap190og_crop_clip_keeps_only_the_loop",
            "gaps190kf_clip_brace_drags_as_live",
        ];
        // Two --filter groups: both must hit (OR inside a group); LYNX_TEST
        // is appended as its own group, as in the C++.
        let options = parse_runner_options(
            &cli_args(&["--filter", "picker,brace", "--exclude", "tiles"]),
            Some("fl"),
        )
        .unwrap();
        assert_eq!(select_test_indices(&names, &options), [0]);
        let options = parse_runner_options(&cli_args(&["--filter", "picker,brace"]), None).unwrap();
        assert_eq!(select_test_indices(&names, &options), [0, 1, 3]);
    }

    #[test]
    fn weights_parse_name_ms_pairs_with_later_lines_winning() {
        let weights = parse_weights("slow_test 120.5\nfast_test 3\nslow_test 99\nleftover");
        assert_eq!(weights.len(), 2);
        assert_eq!(weights["slow_test"], 99.0);
        assert_eq!(weights["fast_test"], 3.0);
        assert!(parse_weights("").is_empty());
    }

    // The C++ loop is `while (in >> name >> ms)`, so a failed `>> ms`
    // ends the read: the pair is dropped and the rest of the file with it.
    #[test]
    fn weights_stop_at_the_first_failed_extraction() {
        assert_eq!(parse_weights("a 10 b xyz c 5"), [( "a".to_owned(), 10.0)].into());
        assert!(parse_weights("a 1e999 b 5").is_empty(), "overflow sets failbit");
        assert!(parse_weights("a 1e b 5").is_empty(), "a bare exponent fails");
        assert!(parse_weights("a 1e+ b 5").is_empty());
        assert!(parse_weights("a inf b 5").is_empty(), "num_get rejects inf");
        assert!(parse_weights("a . b 5").is_empty());
        // ...but underflow to zero is a successful extraction.
        assert_eq!(parse_weights("a 1e-999 b 5")["a"], 0.0);
    }

    // `>> double` leaves the rest of the token in the stream, where the
    // next `>> name` picks it up (`12abc` -> 12, then name `abc`).
    #[test]
    fn weights_consume_only_the_numeric_prefix() {
        assert_eq!(parse_weights("a 12abc 5"), [("a".to_owned(), 12.0), ("abc".to_owned(), 5.0)].into());
        assert_eq!(parse_weights("a 1..2 5")["a"], 1.0);
        assert_eq!(parse_weights("a 1..2 5")[".2"], 5.0);
        assert_eq!(parse_weights("a .5e2x 5")["a"], 50.0);
        assert_eq!(parse_weights("a .5e2x 5")["x"], 5.0);
        assert_eq!(parse_weights("a +.5 b -3")["b"], -3.0);
    }

    #[test]
    fn shard_without_weights_splits_by_index_modulo_shards() {
        let names = ["t0", "t1", "t2", "t3", "t4", "t5"];
        for (shard, want) in [(0, vec![0, 2, 4]), (1, vec![1, 3, 5])] {
            let mut options = RunnerOptions::new();
            options.shard = shard;
            options.shards = 2;
            assert_eq!(shard_of(&names, &options, &Default::default()), want);
        }
        let one = RunnerOptions::new();
        assert_eq!(shard_of(&names, &one, &Default::default()), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn shard_with_weights_balances_longest_first_on_least_loaded() {
        let names = ["t0", "t1", "t2", "t3", "t4", "t5"];
        let weights = parse_weights("t0 100\nt1 90\nt2 80\nt3 70\nt4 60\nt5 50\n");
        let mut options = RunnerOptions::new();
        options.shards = 3;
        // Longest first: t0->0, t1->1, t2->2, t3->2 (80), t4->1 (90), t5->0 (100).
        for (shard, want) in [(0, vec![0, 5]), (1, vec![1, 4]), (2, vec![2, 3])] {
            options.shard = shard;
            assert_eq!(shard_of(&names, &options, &weights), want);
        }
        // Unknown tests weigh 50 ms, as in the C++.
        let weights = parse_weights("t0 100\n");
        options.shard = 0;
        options.shards = 2;
        assert_eq!(shard_of(&names, &options, &weights), [0, 3, 5]);
    }

    #[test]
    fn selected_tests_compose_filter_exclude_and_shard() {
        let names = [
            "gap169k_picker_selection_like_fl",
            "gap169k_picker_tiles_fit",
            "gap169k_render_plan_and_warnings",
            "other_case",
        ];
        let options = parse_runner_options(
            &cli_args(&["--filter", "gap169k", "--exclude", "tiles", "--shard", "2/2"]),
            None,
        )
        .unwrap();
        assert_eq!(
            selected_tests(&names, &options, &Default::default()),
            ["gap169k_render_plan_and_warnings"]
        );
    }

    #[test]
    fn runner_args_round_trip_through_parse_runner_options() {
        let options = parse_runner_options(
            &cli_args(&[
                "some/flp/folder",
                "--list",
                "--filter",
                "picker,brace",
                "--filter",
                "fl",
                "--exclude",
                "tiles",
                "--shard",
                "2/3",
                "--weights",
                "weights.txt",
                "--times",
                "times.txt",
                "--no-times",
            ]),
            None,
        )
        .unwrap();
        let reparsed = parse_runner_options(&runner_args(&options), None).unwrap();
        assert_eq!(reparsed, options);
        assert_eq!(runner_args(&RunnerOptions::default()), Vec::<String>::new());
    }

    #[test]
    fn cargo_filter_is_only_a_single_plain_filter() {
        let plain = parse_runner_options(&cli_args(&["--filter", "picker"]), None).unwrap();
        assert_eq!(cargo_filter(&plain).as_deref(), Some("picker"));
        assert_eq!(legacy_filter(&plain).as_deref(), Some("picker"));
        for args in [
            vec!["--filter", "picker,brace"],
            vec!["--filter", "picker", "--filter", "fl"],
            vec!["--filter", "picker", "--exclude", "tiles"],
            vec!["--filter", "picker", "--shard", "1/2"],
        ] {
            let options = parse_runner_options(&cli_args(&args), None).unwrap();
            assert_eq!(legacy_filter(&options), None, "{args:?}");
        }
        // --shard has no cargo equivalent, but a plain part still filters cargo.
        let sharded = parse_runner_options(&cli_args(&["--filter", "picker", "--shard", "1/2"]), None).unwrap();
        assert_eq!(cargo_filter(&sharded).as_deref(), Some("picker"));
        assert_eq!(cargo_filter(&RunnerOptions::default()), None);
    }

    // C++ `splitCommas("")` and `splitCommas(",")` are both empty, and
    // `any_of` over an empty group is false: `--filter ""` runs nothing.
    // Cargo gets the impossible-substring sentinel instead of the whole
    // crate, while the oracle still receives the real empty `--filter`.
    #[test]
    fn empty_filter_group_matches_nothing_like_the_cpp_runner() {
        let names = ["gap169k_picker_selection_like_fl", "other_case"];
        for spec in ["", ","] {
            let options = parse_runner_options(&cli_args(&["--filter", spec]), None).unwrap();
            assert_eq!(options.filters, [Vec::<String>::new()], "{spec:?}");
            assert!(select_test_indices(&names, &options).is_empty(), "{spec:?}");
            assert_eq!(cargo_filter(&options).as_deref(), Some(NO_MATCH_FILTER), "{spec:?}");
            assert_eq!(legacy_filter(&options), None, "{spec:?}");
            assert_eq!(runner_args(&options), ["--filter".to_owned(), String::new()], "{spec:?}");
        }
        // An empty group sinks the whole selection even beside a good one.
        let options = parse_runner_options(&cli_args(&["--filter", "picker", "--filter", ""]), None).unwrap();
        assert!(select_test_indices(&names, &options).is_empty());
        assert_eq!(cargo_filter(&options).as_deref(), Some(NO_MATCH_FILTER));
        // LYNX_TEST="" is a group holding one empty part, not an empty
        // group: `strstr(name, "")` always hits, so everything matches.
        let options = parse_runner_options(&cli_args(&[]), Some("")).unwrap();
        assert_eq!(select_test_indices(&names, &options), [0, 1]);
        assert_eq!(cargo_filter(&options), None);
    }

    #[test]
    fn weights_file_reads_like_shard_of_and_missing_is_empty() {
        let dir = TempDir::new();
        let missing = dir.path().join("no-such-weights.txt");
        assert!(read_weights_file(&missing).is_empty());
        // A directory cannot be extracted from either.
        assert!(read_weights_file(dir.path()).is_empty());

        let path = dir.path().join("weights.txt");
        fs::write(&path, "t0 100\nt1 90\nt2 80\nt3 70\nt4 60\nt5 50\n").unwrap();
        let weights = read_weights_file(&path);
        let names = ["t0", "t1", "t2", "t3", "t4", "t5"];
        let mut options = RunnerOptions::new();
        options.shards = 3;
        options.shard = 2;
        assert_eq!(
            selected_tests(&names, &options, &weights),
            ["t2", "t3"],
            "file weights balance longest-first, as in shardOf"
        );
        // With no readable weights file the same shard is index modulo 3.
        let no_weights = read_weights_file(&missing);
        assert_eq!(selected_tests(&names, &options, &no_weights), ["t2", "t5"]);
    }

    #[test]
    fn list_output_is_one_name_per_line_and_round_trips() {
        let names = ["gap169k_picker_selection_like_fl", "gap190og_crop_clip_keeps_only_the_loop"];
        let text = format_list_output(&names);
        assert_eq!(
            text,
            "gap169k_picker_selection_like_fl\ngap190og_crop_clip_keeps_only_the_loop\n"
        );
        assert_eq!(format_list_output(&[]), "");
        let parsed = parse_cpp_run_output(&text);
        let parsed_names: Vec<&str> = parsed.tests.iter().map(|test| test.name.as_str()).collect();
        assert_eq!(parsed_names, names);
        assert!(parsed.tests.iter().all(|test| test.time_ms.is_none() && test.failures.is_empty()));
    }

    #[test]
    fn summary_shows_runner_options_when_set() {
        let mut record = RunRecord {
            filter: "picker".into(),
            options: parse_runner_options(
                &cli_args(&["--filter", "picker", "--shard", "2/3"]),
                None,
            )
            .unwrap(),
            crate_name: "lynx-parity".into(),
            oracle: result("./oracle.sh", true, 0),
            rust: result("cargo", true, 0),
        };
        record.oracle.stdout = "1 checks, 0 failures\n".into();
        let text = summary(&record);
        assert!(text.contains("- runner options: `--filter picker --shard 2/3`"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn run_oracle_options_passes_the_full_runner_argv() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let script = dir.path().join("oracle.sh");
        fs::write(&script, "#!/bin/sh\nfor a in \"$@\"; do echo \"arg=$a\"; done\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let options = parse_runner_options(
            &cli_args(&["--filter", "picker,brace", "--shard", "2/3", "--no-times"]),
            None,
        )
        .unwrap();
        let result = run_oracle_options(&script, &options).unwrap();
        assert!(result.success);
        assert_eq!(
            result.stdout,
            "arg=--filter\narg=picker,brace\narg=--shard\narg=2/3\narg=--no-times\n"
        );
        assert_eq!(
            result.args,
            ["--filter", "picker,brace", "--shard", "2/3", "--no-times"]
        );
    }

    fn timing(name: &str, time_ms: f64) -> TestTiming {
        TestTiming { name: name.to_owned(), time_ms }
    }

    #[test]
    fn times_file_format_rounds_like_llround() {
        let timings = [
            timing("gap169k_picker_selection_like_fl", 12.5),
            timing("gap190og_crop_clip_keeps_only_the_loop", 12.4),
            timing("gaps190kf_clip_brace_drags_as_live", 3.0),
        ];
        assert_eq!(
            format_times_file(&timings),
            "gap169k_picker_selection_like_fl 13\n\
             gap190og_crop_clip_keeps_only_the_loop 12\n\
             gaps190kf_clip_brace_drags_as_live 3\n"
        );
        assert_eq!(format_times_file(&[]), "");
    }

    #[test]
    fn slowest_footer_matches_the_cpp_printf_shape() {
        let timings = [timing("fast_test", 500.0), timing("slow_test", 1500.0)];
        let options = RunnerOptions::default();
        assert_eq!(
            format_slowest_footer(&timings, &options),
            "\n  2 tests in 2.0 s; slowest:\n       1.5 s  slow_test\n       0.5 s  fast_test\n"
        );
        // Nothing unless times are on and more than one test ran.
        let mut no_times = RunnerOptions::default();
        no_times.times = false;
        assert_eq!(format_slowest_footer(&timings, &no_times), "");
        assert_eq!(format_slowest_footer(&timings[..1], &options), "");
        // Shard suffix only when sharded, 1-based as printed by the C++.
        let mut sharded = parse_runner_options(&cli_args(&["--shard", "2/3"]), None).unwrap();
        sharded.times = true;
        assert!(
            format_slowest_footer(&timings, &sharded)
                .starts_with("\n  2 tests in 2.0 s (shard 2/3); slowest:\n")
        );
    }

    #[test]
    fn slowest_footer_keeps_at_most_fifteen_slowest() {
        let timings: Vec<TestTiming> =
            (0..20).map(|i| timing(&format!("t{i}"), f64::from(i * 100))).collect();
        let footer = format_slowest_footer(&timings, &RunnerOptions::default());
        assert!(footer.starts_with("\n  20 tests in 19.0 s; slowest:\n"), "{footer}");
        assert_eq!(footer.lines().filter(|line| line.contains(" s  t")).count(), 15);
        assert!(footer.contains(" s  t19\n"), "{footer}");
        assert!(footer.contains(" s  t5\n"), "{footer}");
        assert!(!footer.contains(" s  t4\n"), "{footer}");
    }

    // The C++ `main` print loop (tests/tests.cpp): name line, FAILED
    // lines, `  time %.0f ms`, slowest footer, checks line. The `%.0f`
    // time line rounds half-to-even (12.5 -> "12"), unlike the --times
    // file's llround (12.5 -> 13, see format_times_file).
    #[test]
    fn cpp_run_output_reproduces_the_main_print_loop() {
        let tests = [
            CppTestOutcome {
                name: "gap169k_picker_selection_like_fl".into(),
                failures: vec!["tests/Gap169kTests.inc:42: s.items == expected".into()],
                time_ms: Some(12.5),
            },
            CppTestOutcome {
                name: "gap190og_crop_clip_keeps_only_the_loop".into(),
                failures: Vec::new(),
                time_ms: Some(3.0),
            },
        ];
        let text = format_cpp_run_output(&tests, 7, 1, &RunnerOptions::default());
        assert_eq!(
            text,
            "gap169k_picker_selection_like_fl\n\
             \u{20} FAILED tests/Gap169kTests.inc:42: s.items == expected\n\
             \u{20} time 12 ms\n\
             gap190og_crop_clip_keeps_only_the_loop\n\
             \u{20} time 3 ms\n\
             \n\
             \u{20} 2 tests in 0.0 s; slowest:\n\
             \u{20}      0.0 s  gap169k_picker_selection_like_fl\n\
             \u{20}      0.0 s  gap190og_crop_clip_keeps_only_the_loop\n\
             \n\
             7 checks, 1 failures\n"
        );
    }

    #[test]
    fn cpp_run_output_round_trips_and_honours_no_times() {
        let tests = [
            CppTestOutcome { name: "alpha_test".into(), failures: Vec::new(), time_ms: Some(2000.0) },
            CppTestOutcome {
                name: "beta_test".into(),
                failures: vec!["tests/tests.cpp:1: cond".into()],
                time_ms: Some(1000.0),
            },
        ];
        let text = format_cpp_run_output(&tests, 9, 1, &RunnerOptions::default());
        let parsed = parse_cpp_run_output(&text);
        assert_eq!(parsed.tests, tests);
        assert_eq!((parsed.checks, parsed.failures), (Some(9), Some(1)));
        assert_eq!(parsed.footer_tests, Some(2));
        assert_eq!(parsed.slowest.len(), 2);

        // --no-times: no time lines and no footer, checks line remains.
        let mut no_times = RunnerOptions::default();
        no_times.times = false;
        let text = format_cpp_run_output(&tests, 9, 1, &no_times);
        assert!(!text.contains("time ") && !text.contains("slowest"), "{text}");
        assert!(text.ends_with("\n9 checks, 1 failures\n"), "{text}");
        let parsed = parse_cpp_run_output(&text);
        assert!(parsed.tests.iter().all(|test| test.time_ms.is_none()));

        // No tests ran: just the checks line, blank-line led as printed.
        assert_eq!(
            format_cpp_run_output(&[], 0, 0, &RunnerOptions::default()),
            "\n0 checks, 0 failures\n"
        );
    }

    #[test]
    fn slowest_footer_round_trips_through_the_cpp_parser() {
        let timings = [timing("alpha_test", 2000.0), timing("beta_test", 1000.0), timing("gamma_test", 500.0)];
        let mut text = String::from("alpha_test\n  time 2000 ms\nbeta_test\n  time 1000 ms\ngamma_test\n  time 500 ms\n");
        text.push_str(&format_slowest_footer(&timings, &RunnerOptions::default()));
        text.push_str("\n9 checks, 0 failures\n");
        let parsed = parse_cpp_run_output(&text);
        assert_eq!(parsed.footer_tests, Some(3));
        assert_eq!(parsed.slowest, timings);
        assert_eq!(test_timings(&parsed), timings);
    }

    #[test]
    fn slowest_header_parses_the_shard_suffix() {
        let text = "\
gap169k_picker_selection_like_fl\n\
  time 1500 ms\n\
\n\
  18 tests in 12.3 s (shard 2/3); slowest:\n\
     1.5 s  gap169k_picker_selection_like_fl\n\
\n\
1 checks, 0 failures\n";
        let parsed = parse_cpp_run_output(text);
        assert_eq!(parsed.tests.len(), 1, "footer lines are not tests");
        assert_eq!(parsed.footer_tests, Some(18));
        assert_eq!(parsed.footer_shard, Some((2, 3)));
        assert_eq!(parsed.slowest, [timing("gap169k_picker_selection_like_fl", 1500.0)]);
    }

    #[test]
    fn store_writes_the_times_file_named_in_the_options() {
        let dir = TempDir::new();
        let times_path = dir.path().join("times.txt");
        let mut record = RunRecord {
            filter: String::new(),
            options: parse_runner_options(
                &cli_args(&["--times", times_path.to_str().unwrap()]),
                None,
            )
            .unwrap(),
            crate_name: "lynx-parity".into(),
            oracle: result("./oracle.sh", true, 0),
            rust: result("cargo", true, 0),
        };
        record.oracle.stdout = "\
gap169k_picker_selection_like_fl\n\
  time 12 ms\n\
gap190og_crop_clip_keeps_only_the_loop\n\
  time 3 ms\n\
\n\
2 checks, 0 failures\n"
            .into();
        store(&record, dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(&times_path).unwrap(),
            "gap169k_picker_selection_like_fl 12\ngap190og_crop_clip_keeps_only_the_loop 3\n"
        );
        let summary = fs::read_to_string(dir.path().join("summary.md")).unwrap();
        assert!(summary.contains("2 tests in 0.0 s; slowest:"), "{summary}");
        assert!(summary.contains("gap169k_picker_selection_like_fl"), "{summary}");
    }

    // With --no-times the oracle output has no `time` lines to parse,
    // but the C++ runner writes the --times file itself from its `took`
    // list either way. `store` must not clobber that file with the empty
    // parsed form; only a missing file gets the empty parsed form.
    #[test]
    fn store_preserves_the_oracle_times_file_under_no_times() {
        let dir = TempDir::new();
        let times_path = dir.path().join("times.txt");
        fs::write(&times_path, "gap169k_picker_selection_like_fl 12\n").unwrap();
        let mut record = RunRecord {
            filter: String::new(),
            options: parse_runner_options(
                &cli_args(&["--no-times", "--times", times_path.to_str().unwrap()]),
                None,
            )
            .unwrap(),
            crate_name: "lynx-parity".into(),
            oracle: result("./oracle.sh", true, 0),
            rust: result("cargo", true, 0),
        };
        record.oracle.stdout = "gap169k_picker_selection_like_fl\n\n2 checks, 0 failures\n".into();
        store(&record, dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(&times_path).unwrap(),
            "gap169k_picker_selection_like_fl 12\n",
            "the oracle's own --times file survives --no-times"
        );

        // No oracle-written file: the parsed (timeless) form is written.
        let fresh = dir.path().join("fresh-times.txt");
        record.options = parse_runner_options(
            &cli_args(&["--no-times", "--times", fresh.to_str().unwrap()]),
            None,
        )
        .unwrap();
        store(&record, dir.path()).unwrap();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "");
    }

    #[cfg(unix)]
    #[test]
    fn runs_a_script_without_the_executable_bit_through_bash() {
        let dir = TempDir::new();
        let script = dir.path().join("oracle.sh");
        fs::write(&script, "#!/bin/sh\necho \"filter=$1\"\n").unwrap();

        let result = run_oracle(&script, "adr").unwrap();
        assert!(result.success);
        assert_eq!(result.stdout.trim(), "filter=adr");
    }
}

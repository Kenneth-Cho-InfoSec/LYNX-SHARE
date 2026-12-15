//! Command line interface for the parity and audit tooling.
//!
//! ```text
//! lynx-parity report --rust-tests rust-tests.txt [--index parity/test-index.tsv]
//!                    [--crates-dir crates] [--format text|markdown]
//!                    [--min-score N] [--min-shared N]
//! lynx-parity run    --crate lynx-core --filter adr --out parity-logs
//!                    [--oracle scripts/oracle.sh] [--rust-dir .]
//! lynx-parity audit  [--crates-dir crates] [--format text|markdown]
//! ```

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use lynx_parity::{
    Baseline, OutputFormat, Rules, attribute_crates, audit_source, build_crate_diff,
    build_gap_report, build_triage, compare_baseline, format_audit, format_diff, format_gap_report,
    format_parity, format_parity_explained, format_triage, map_tests, parse_index,
    parse_rust_test_list, parse_runner_options, run_and_store_with_options,
    scan_cpp_source_areas, scan_crate_modules,
};

const USAGE: &str = "\
usage: lynx-parity <command> [options]

commands:
  report   compare the C++ test index with a Rust test list
           --rust-tests <file|->  cargo test -- --list output (required)
           --index <file>        default parity/test-index.tsv
           --crates-dir <dir>    default crates (used to attribute tests to crates)
           --format <text|markdown|json>
           --json                same as --format json
           --explain             show why each pair matched
           --min-score <n>       default 5
           --min-shared <n>      default 2
           --baseline <file>     default parity/parity-baseline.tsv
           --check               compare with the baseline, fail on regressions
           --fail-on-new-cpp-only  with --check: also fail on new C++-only tests
           --write-baseline      write the current numbers to --baseline
           --diff <crate>        list C++-only and Rust-only tests for one crate
  triage   group unmatched C++ tests by include file and crate
           --rust-tests <file|->  required
           --index <file>        default parity/test-index.tsv
           --crates-dir <dir>    default crates
           --format <text|markdown|json>
           --json                same as --format json
           --out <file|->        default parity/TRIAGE.md (or .json/.txt)
           --min-score <n>       default 5
           --min-shared <n>      default 2
  gap      unmatched C++ tests by area, file prefix and owning crate
           --rust-tests <file|->  required
           --index <file>        default parity/test-index.tsv
           --crates-dir <dir>    default crates
           --cpp-tests <dir>     default ../tests (C++ includes for area fallback)
           --out <file|->        default parity/GAP_REPORT.md
           --min-score <n>       default 5
           --min-shared <n>      default 2
  run      run the oracle and the Rust tests side by side
           --crate <name>        required
           --out <dir>           default parity-logs
           --oracle <script>     default scripts/oracle.sh
           --rust-dir <dir>      default .
           C++ runner options are passed through (--filter/--exclude are
           repeatable, --shard i/n, --weights/--times <file>, --no-times,
           --list, a positional FL Data folder; the LYNX_TEST environment
           variable adds one filter group). A plain single --filter keeps
           the one-argument oracle call; richer options are passed as full
           runner argv, which the oracle script must forward with \"$@\".
  audit    scan the Rust sources
           --crates-dir <dir>    default crates
           --format <text|markdown|json>
           --json                same as --format json
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("lynx-parity: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Write to stdout, tolerating a closed pipe (for example `... | head`).
fn emit(text: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn dispatch(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first() else {
        emit(USAGE);
        return Ok(());
    };
    let rest = &args[1..];
    match command.as_str() {
        "report" => report(rest),
        "triage" => triage(rest),
        "gap" => gap(rest),
        "run" => run(rest),
        "audit" => audit(rest),
        "help" | "-h" | "--help" => {
            emit(USAGE);
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

fn value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn format_value(value: &str) -> Result<OutputFormat, String> {
    OutputFormat::parse(value).ok_or_else(|| format!("unknown format {value:?}, use text or markdown"))
}

fn read_input(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| format!("cannot read stdin: {error}"))?;
        Ok(text)
    } else {
        fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))
    }
}

fn report(args: &[String]) -> Result<(), String> {
    let mut index_path = "parity/test-index.tsv".to_owned();
    let mut rust_tests_path: Option<String> = None;
    let mut crates_dir = "crates".to_owned();
    let mut format = OutputFormat::Text;
    let mut explain = false;
    let mut min_score = Rules::default().min_score;
    let mut min_shared = Rules::default().min_shared;
    let mut baseline_path = "parity/parity-baseline.tsv".to_owned();
    let mut check = false;
    let mut write_baseline = false;
    let mut fail_on_new_cpp_only = false;
    let mut diff_crate: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--index" => index_path = value(args, &mut i, "--index")?,
            "--rust-tests" => rust_tests_path = Some(value(args, &mut i, "--rust-tests")?),
            "--crates-dir" => crates_dir = value(args, &mut i, "--crates-dir")?,
            "--format" => format = format_value(&value(args, &mut i, "--format")?)?,
            "--json" => format = OutputFormat::Json,
            "--explain" => explain = true,
            "--baseline" => baseline_path = value(args, &mut i, "--baseline")?,
            "--check" => check = true,
            "--write-baseline" => write_baseline = true,
            "--fail-on-new-cpp-only" => fail_on_new_cpp_only = true,
            "--diff" => diff_crate = Some(value(args, &mut i, "--diff")?),
            "--min-score" => {
                min_score = value(args, &mut i, "--min-score")?
                    .parse()
                    .map_err(|_| "--min-score needs a number".to_owned())?
            }
            "--min-shared" => {
                min_shared = value(args, &mut i, "--min-shared")?
                    .parse()
                    .map_err(|_| "--min-shared needs a number".to_owned())?
            }
            other => return Err(format!("unknown report option {other:?}")),
        }
        i += 1;
    }

    if check && write_baseline {
        return Err("--check and --write-baseline cannot be combined".to_owned());
    }
    if fail_on_new_cpp_only && !check {
        return Err("--fail-on-new-cpp-only needs --check".to_owned());
    }
    let modes = usize::from(check) + usize::from(write_baseline) + usize::from(diff_crate.is_some());
    if modes > 1 {
        return Err("--check, --write-baseline and --diff cannot be combined".to_owned());
    }
    let Some(rust_tests_path) = rust_tests_path else {
        return Err("report needs --rust-tests <file|->".to_owned());
    };

    let cpp = parse_index(&read_input(&index_path)?).map_err(|error| error.to_string())?;
    let mut rust_tests = parse_rust_test_list(&read_input(&rust_tests_path)?);
    let modules = if Path::new(&crates_dir).is_dir() {
        scan_crate_modules(Path::new(&crates_dir))
            .map_err(|error| format!("cannot scan {crates_dir}: {error}"))?
    } else {
        Default::default()
    };
    attribute_crates(&mut rust_tests, &modules);

    let result = map_tests(&cpp, &rust_tests, &Rules { min_score, min_shared });

    if let Some(diff_crate) = diff_crate {
        let triage = build_triage(&cpp, &rust_tests, &result, &modules);
        let baseline = if Path::new(&baseline_path).is_file() {
            Some(
                Baseline::parse(
                    &fs::read_to_string(&baseline_path)
                        .map_err(|error| format!("cannot read {baseline_path}: {error}"))?,
                )?,
            )
        } else {
            None
        };
        let diff = build_crate_diff(
            &diff_crate,
            &cpp,
            &rust_tests,
            &result,
            &triage,
            baseline.as_ref(),
        );
        emit(&format_diff(&diff, format));
        return Ok(());
    }

    if check || write_baseline {
        let triage = build_triage(&cpp, &rust_tests, &result, &modules);
        let current = Baseline::from_data(&cpp, &result, &rust_tests, &triage);
        if write_baseline {
            fs::write(&baseline_path, current.to_tsv())
                .map_err(|error| format!("cannot write {baseline_path}: {error}"))?;
            emit(&format!("wrote {baseline_path}\n"));
            return Ok(());
        }
        let text = fs::read_to_string(&baseline_path)
            .map_err(|error| format!("cannot read {baseline_path}: {error}"))?;
        let expected = Baseline::parse(&text)?;
        let checked = compare_baseline(&expected, &current);
        if !checked.ok() {
            return Err(checked.format());
        }
        if fail_on_new_cpp_only && !checked.new_cpp_only.is_empty() {
            return Err(checked.format());
        }
        emit(&checked.format());
        return Ok(());
    }

    let rendered = if explain {
        format_parity_explained(&result, &cpp, &rust_tests, format)
    } else {
        format_parity(&result, &cpp, &rust_tests, format)
    };
    emit(&rendered);
    Ok(())
}

fn triage(args: &[String]) -> Result<(), String> {
    let mut index_path = "parity/test-index.tsv".to_owned();
    let mut rust_tests_path: Option<String> = None;
    let mut crates_dir = "crates".to_owned();
    let mut out: Option<String> = None;
    let mut format = OutputFormat::Markdown;
    let mut min_score = Rules::default().min_score;
    let mut min_shared = Rules::default().min_shared;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--index" => index_path = value(args, &mut i, "--index")?,
            "--rust-tests" => rust_tests_path = Some(value(args, &mut i, "--rust-tests")?),
            "--crates-dir" => crates_dir = value(args, &mut i, "--crates-dir")?,
            "--out" => out = Some(value(args, &mut i, "--out")?),
            "--format" => format = format_value(&value(args, &mut i, "--format")?)?,
            "--json" => format = OutputFormat::Json,
            "--min-score" => {
                min_score = value(args, &mut i, "--min-score")?
                    .parse()
                    .map_err(|_| "--min-score needs a number".to_owned())?
            }
            "--min-shared" => {
                min_shared = value(args, &mut i, "--min-shared")?
                    .parse()
                    .map_err(|_| "--min-shared needs a number".to_owned())?
            }
            other => return Err(format!("unknown triage option {other:?}")),
        }
        i += 1;
    }

    let Some(rust_tests_path) = rust_tests_path else {
        return Err("triage needs --rust-tests <file|->".to_owned());
    };

    let cpp = parse_index(&read_input(&index_path)?).map_err(|error| error.to_string())?;
    let mut rust_tests = parse_rust_test_list(&read_input(&rust_tests_path)?);
    let modules = scan_crate_modules(Path::new(&crates_dir))
        .map_err(|error| format!("cannot scan {crates_dir}: {error}"))?;
    attribute_crates(&mut rust_tests, &modules);

    let result = map_tests(&cpp, &rust_tests, &Rules { min_score, min_shared });
    let triage = build_triage(&cpp, &rust_tests, &result, &modules);
    let rendered = format_triage(&triage, format);

    let path = out.unwrap_or_else(|| {
        match format {
            OutputFormat::Markdown => "parity/TRIAGE.md",
            OutputFormat::Text => "parity/TRIAGE.txt",
            OutputFormat::Json => "parity/TRIAGE.json",
        }
        .to_owned()
    });
    if path == "-" {
        emit(&rendered);
    } else {
        fs::write(&path, rendered).map_err(|error| format!("cannot write {path}: {error}"))?;
        emit(&format!("wrote {path}\n"));
    }
    Ok(())
}

fn gap(args: &[String]) -> Result<(), String> {
    let mut index_path = "parity/test-index.tsv".to_owned();
    let mut rust_tests_path: Option<String> = None;
    let mut crates_dir = "crates".to_owned();
    let mut cpp_tests_dir = "../tests".to_owned();
    let mut out = "parity/GAP_REPORT.md".to_owned();
    let mut min_score = Rules::default().min_score;
    let mut min_shared = Rules::default().min_shared;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--index" => index_path = value(args, &mut i, "--index")?,
            "--rust-tests" => rust_tests_path = Some(value(args, &mut i, "--rust-tests")?),
            "--crates-dir" => crates_dir = value(args, &mut i, "--crates-dir")?,
            "--cpp-tests" => cpp_tests_dir = value(args, &mut i, "--cpp-tests")?,
            "--out" => out = value(args, &mut i, "--out")?,
            "--min-score" => {
                min_score = value(args, &mut i, "--min-score")?
                    .parse()
                    .map_err(|_| "--min-score needs a number".to_owned())?
            }
            "--min-shared" => {
                min_shared = value(args, &mut i, "--min-shared")?
                    .parse()
                    .map_err(|_| "--min-shared needs a number".to_owned())?
            }
            other => return Err(format!("unknown gap option {other:?}")),
        }
        i += 1;
    }

    let Some(rust_tests_path) = rust_tests_path else {
        return Err("gap needs --rust-tests <file|->".to_owned());
    };

    let cpp = parse_index(&read_input(&index_path)?).map_err(|error| error.to_string())?;
    let mut rust_tests = parse_rust_test_list(&read_input(&rust_tests_path)?);
    let modules = scan_crate_modules(Path::new(&crates_dir))
        .map_err(|error| format!("cannot scan {crates_dir}: {error}"))?;
    attribute_crates(&mut rust_tests, &modules);

    let source_areas = scan_cpp_source_areas(Path::new(&cpp_tests_dir))
        .map_err(|error| format!("cannot scan {cpp_tests_dir}: {error}"))?;

    let result = map_tests(&cpp, &rust_tests, &Rules { min_score, min_shared });
    let triage = build_triage(&cpp, &rust_tests, &result, &modules);
    let rendered = format_gap_report(&build_gap_report(&triage, &source_areas));

    if out == "-" {
        emit(&rendered);
    } else {
        fs::write(&out, rendered).map_err(|error| format!("cannot write {out}: {error}"))?;
        emit(&format!("wrote {out}\n"));
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let mut crate_name: Option<String> = None;
    let mut out = "parity-logs".to_owned();
    let mut oracle = "scripts/oracle.sh".to_owned();
    let mut rust_dir = ".".to_owned();
    // Everything else is C++ runner argv, parsed by `parse_runner_options`.
    let mut runner_cli: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--crate" => crate_name = Some(value(args, &mut i, "--crate")?),
            "--out" => out = value(args, &mut i, "--out")?,
            "--oracle" => oracle = value(args, &mut i, "--oracle")?,
            "--rust-dir" => rust_dir = value(args, &mut i, "--rust-dir")?,
            "--filter" | "--exclude" | "--shard" | "--weights" | "--times" => {
                runner_cli.push(args[i].clone());
                if let Some(next) = args.get(i + 1) {
                    runner_cli.push(next.clone());
                    i += 1;
                }
            }
            other => runner_cli.push(other.to_owned()),
        }
        i += 1;
    }

    let lynx_test = std::env::var("LYNX_TEST").ok();
    let options = parse_runner_options(&runner_cli, lynx_test.as_deref())?;

    let Some(crate_name) = crate_name else {
        return Err("run needs --crate <name>".to_owned());
    };

    let record = run_and_store_with_options(
        Path::new(&oracle),
        Path::new(&rust_dir),
        &crate_name,
        &options,
        Path::new(&out),
    )
    .map_err(|error| format!("run failed: {error}"))?;

    emit(&format!("wrote {}\n", Path::new(&out).display()));
    emit(&lynx_parity::runner::summary(&record));
    Ok(())
}

fn audit(args: &[String]) -> Result<(), String> {
    let mut crates_dir = "crates".to_owned();
    let mut format = OutputFormat::Text;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--crates-dir" => crates_dir = value(args, &mut i, "--crates-dir")?,
            "--format" => format = format_value(&value(args, &mut i, "--format")?)?,
            "--json" => format = OutputFormat::Json,
            other => return Err(format!("unknown audit option {other:?}")),
        }
        i += 1;
    }

    let report = audit_source(Path::new(&crates_dir))
        .map_err(|error| format!("cannot scan {crates_dir}: {error}"))?;
    emit(&format_audit(&report, format));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::run;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn run_rejects_bad_shard_with_the_cpp_message() {
        assert_eq!(
            run(&args(&["--crate", "lynx-parity", "--shard", "0/3"])),
            Err("lynx_tests: --shard wants i/n with 1 <= i <= n, not 0/3".to_owned())
        );
    }

    #[test]
    fn run_rejects_unknown_runner_option_and_missing_filter_value() {
        assert_eq!(
            run(&args(&["--crate", "lynx-parity", "--bogus"])),
            Err("lynx_tests: unknown option --bogus".to_owned())
        );
        assert_eq!(
            run(&args(&["--crate", "lynx-parity", "--filter"])),
            Err("lynx_tests: --filter needs a value".to_owned())
        );
    }

    #[test]
    fn run_still_needs_a_crate_after_valid_runner_options() {
        assert_eq!(
            run(&args(&["--filter", "picker", "--shard", "1/2"])),
            Err("run needs --crate <name>".to_owned())
        );
    }
}

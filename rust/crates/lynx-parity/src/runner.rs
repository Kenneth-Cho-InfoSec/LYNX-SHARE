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
    let direct = || {
        let mut command = Command::new(script);
        if !filter.is_empty() {
            command.arg(filter);
        }
        command
    };
    match retry_exec(direct) {
        // The checked-in script may not carry the executable bit; a bash script can
        // still be run through its interpreter.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => retry_exec(|| {
            let mut command = Command::new("bash");
            command.arg(script);
            if !filter.is_empty() {
                command.arg(filter);
            }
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
    let record = RunRecord {
        filter: filter.to_owned(),
        crate_name: crate_name.to_owned(),
        oracle,
        rust,
    };
    store(&record, out_dir)?;
    Ok(record)
}

/// Write both outputs and the summary into `out_dir`.
pub fn store(record: &RunRecord, out_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(out_dir)?;
    fs::write(out_dir.join("oracle.stdout.txt"), &record.oracle.stdout)?;
    fs::write(out_dir.join("oracle.stderr.txt"), &record.oracle.stderr)?;
    fs::write(out_dir.join("rust.stdout.txt"), &record.rust.stdout)?;
    fs::write(out_dir.join("rust.stderr.txt"), &record.rust.stderr)?;
    fs::write(out_dir.join("summary.md"), summary(record))?;
    Ok(())
}

fn status_cell(result: &CommandResult) -> String {
    match result.status {
        Some(code) if result.success => format!("{code} (pass)"),
        Some(code) => format!("{code} (fail)"),
        None => "killed by a signal (fail)".to_owned(),
    }
}

/// Markdown summary of a run.
pub fn summary(record: &RunRecord) -> String {
    let mut out = String::from("# Parity run\n\n");
    out.push_str(&format!("- filter: `{}`\n", record.filter));
    out.push_str(&format!("- Rust crate: `{}`\n\n", record.crate_name));
    out.push_str("| suite | command | exit |\n| --- | --- | --- |\n");
    out.push_str(&format!(
        "| C++ oracle | `{} {}` | {} |\n",
        record.oracle.program,
        record.oracle.args.join(" "),
        status_cell(&record.oracle)
    ));
    out.push_str(&format!(
        "| Rust port | `{} {}` | {} |\n",
        record.rust.program,
        record.rust.args.join(" "),
        status_cell(&record.rust)
    ));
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

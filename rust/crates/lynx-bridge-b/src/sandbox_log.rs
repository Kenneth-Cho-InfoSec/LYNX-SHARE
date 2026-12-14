//! The sandbox's diagnostics (`engine/SandboxShared.h`: `processTag` / `trace`).
//!
//! `trace` appends one line to the file named by `LYNX_SANDBOX_LOG`, with a per-process tag in the file name
//! so two processes (LYNX and its child) never write the same file. Off unless the variable is set.

use std::io::Write;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// `processTag`: one random tag per process, the same for every call (the log file's suffix).
pub fn process_tag() -> u32 {
    static TAG: OnceLock<u32> = OnceLock::new();
    *TAG.get_or_init(|| {
        // no random-number dependency: the pid and the clock, mixed
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        (std::process::id().wrapping_mul(2_654_435_761) ^ nanos).wrapping_mul(2_246_822_519) % 1_000_000
    })
}

/// `juce::Time::getMillisecondCounter`: milliseconds since this process first asked (wrapping at 2^32).
pub fn millisecond_counter() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// Appends one line to `<path>.<tag>` (`juce::File::appendText`): the C++ ignores a write error too.
pub fn append_trace(path: &str, tag: u32, millis: u32, what: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{path}.{tag}"))?;
    writeln!(file, "{millis} {what}")
}

/// `trace`: when `LYNX_SANDBOX_LOG` is set, one line per call in that file (per process).
pub fn trace(what: &str) {
    let Ok(path) = std::env::var("LYNX_SANDBOX_LOG") else {
        return;
    };
    if path.is_empty() {
        return;
    }
    let _ = append_trace(&path, process_tag(), millisecond_counter(), what);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("lynx-sandbox-log-{}-{name}", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn the_process_tag_is_stable_and_below_one_million() {
        let tag = process_tag();
        assert!(tag < 1_000_000);
        assert_eq!(tag, process_tag());
    }

    #[test]
    fn trace_appends_one_line_per_message_to_the_tagged_file() {
        let base = temp_base("append");
        let _ = std::fs::remove_file(format!("{base}.42"));
        append_trace(&base, 42, 123, "child: open").unwrap();
        append_trace(&base, 42, 456, "parent: reply received opened").unwrap();
        let text = std::fs::read_to_string(format!("{base}.42")).unwrap();
        assert_eq!(text, "123 child: open\n456 parent: reply received opened\n");
        // another process tag is another file
        append_trace(&base, 7, 1, "x").unwrap();
        assert_eq!(std::fs::read_to_string(format!("{base}.7")).unwrap(), "1 x\n");
        let _ = std::fs::remove_file(format!("{base}.42"));
        let _ = std::fs::remove_file(format!("{base}.7"));
    }

    #[test]
    fn the_millisecond_counter_does_not_go_back() {
        let first = millisecond_counter();
        let second = millisecond_counter();
        assert!(second >= first);
    }
}

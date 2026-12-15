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
    use std::time::Duration;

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

    #[test]
    fn the_millisecond_counter_advances_with_time() {
        // juce::Time::getMillisecondCounter counts real milliseconds
        let first = millisecond_counter();
        std::thread::sleep(Duration::from_millis(20));
        assert!(millisecond_counter() >= first + 5);
    }

    #[test]
    fn an_empty_message_still_gets_a_line() {
        // trace writes "<millis> <what>\n" even when what is empty
        let base = temp_base("empty");
        let _ = std::fs::remove_file(format!("{base}.9"));
        append_trace(&base, 9, 42, "").unwrap();
        assert_eq!(std::fs::read_to_string(format!("{base}.9")).unwrap(), "42 \n");
        let _ = std::fs::remove_file(format!("{base}.9"));
    }

    #[test]
    fn a_log_in_a_missing_directory_fails_quietly() {
        // JUCE's appendText fails and trace ignores the result: an error here, no panic there
        let base = temp_base("no-such-dir/x");
        assert!(append_trace(&base, 3, 1, "x").is_err());
    }

    #[test]
    fn append_trace_keeps_old_text() {
        // juce::File::appendText opens for append: an earlier run's lines stay
        let base = temp_base("append-old");
        let path = format!("{base}.5");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "old line\n").unwrap();
        append_trace(&base, 5, 2, "new line").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old line\n2 new line\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_process_tag_is_shared_by_every_thread() {
        // processTag's function-local static: one tag for the process, whichever thread asks
        let tag = process_tag();
        let tags: Vec<u32> = (0..4)
            .map(|_| std::thread::spawn(process_tag).join().unwrap())
            .collect();
        assert!(tags.iter().all(|t| *t == tag));
    }

    // The only test that touches LYNX_SANDBOX_LOG (kept in one fn: the variable is process-wide).
    #[test]
    fn trace_is_off_until_the_variable_names_a_file() {
        // SandboxShared.h trace(): unset or empty means off; set means one line per call in
        // "<path>.<processTag>"
        let base = temp_base("env");
        let tagged = format!("{base}.{}", process_tag());
        let _ = std::fs::remove_file(&tagged);
        // SAFETY: this is the only test that touches LYNX_SANDBOX_LOG, and no other thread of the
        // test process reads or writes the environment while it runs (Rust 2024 marks set_var unsafe
        // because a concurrent reader could see a torn value; the C++ has no such rule).
        unsafe {
            std::env::remove_var("LYNX_SANDBOX_LOG");
        }
        trace("parent: open");
        assert!(!std::path::Path::new(&tagged).exists());
        unsafe {
            std::env::set_var("LYNX_SANDBOX_LOG", "");
        }
        trace("parent: open");
        assert!(!std::path::Path::new(&tagged).exists());

        unsafe {
            std::env::set_var("LYNX_SANDBOX_LOG", &base);
        }
        trace("parent: open");
        let text = std::fs::read_to_string(&tagged).unwrap();
        let (millis, what) = text.trim_end_matches('\n').split_once(' ').unwrap();
        assert!(millis.parse::<u32>().is_ok(), "{text}");
        assert_eq!(what, "parent: open");
        assert!(text.ends_with("open\n"), "{text}");

        // a log path whose directory is missing: trace stays silent, nothing is written
        unsafe {
            std::env::set_var("LYNX_SANDBOX_LOG", temp_base("no-such-dir/y"));
        }
        trace("parent: reply");
        assert_eq!(std::fs::read_to_string(&tagged).unwrap(), text);

        // the variable is read on every call, as the C++ does: another path is another file
        let other = temp_base("env-two");
        let other_tagged = format!("{other}.{}", process_tag());
        let _ = std::fs::remove_file(&other_tagged);
        unsafe {
            std::env::set_var("LYNX_SANDBOX_LOG", &other);
        }
        trace("parent: second file");
        assert!(std::fs::read_to_string(&other_tagged).unwrap().ends_with("parent: second file\n"));
        let _ = std::fs::remove_file(&other_tagged);

        unsafe {
            std::env::remove_var("LYNX_SANDBOX_LOG");
        }
        let _ = std::fs::remove_file(&tagged);
    }
}

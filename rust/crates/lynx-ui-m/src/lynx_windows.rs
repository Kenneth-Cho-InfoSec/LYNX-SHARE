//! Port of the data rules of `src/ui/LynxWindows.cpp` / `LynxWindows.h`: the registry of LYNX windows on this
//! computer, their one-line messages and inbox names.
//!
//! The FIFO / named pipe, the inbox thread and the file writes are the host's.

use std::path::{Path, PathBuf};

/// One write of a message stays whole (PIPE_BUF is 512 on macOS).
pub const MAX_LINE: usize = 480;

/// A window's entry in the settings folder's "Windows" folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub pid: i32,
    /// the project's name as the window shows it ("" = untitled)
    pub project: String,
    /// where messages to this window go
    pub inbox: String,
    /// the audio device it plays through ("" = none open)
    pub device_type: String,
    pub device_name: String,
    /// when the window started (seconds since 1970)
    pub started: u64,
}

/// The fields that make two entries the same window's (the start time is not one of them).
pub fn same(a: &Entry, b: &Entry) -> bool {
    a.pid == b.pid
        && a.project == b.project
        && a.inbox == b.inbox
        && a.device_type == b.device_type
        && a.device_name == b.device_name
}

/// `update`: the changed entry, or `None` when nothing that the others see changed. The pid, inbox and start time
/// always stay this window's.
pub fn update(me: &Entry, mut next: Entry) -> Option<Entry> {
    next.pid = me.pid;
    next.inbox = me.inbox.clone();
    next.started = me.started;
    (!same(&next, me)).then_some(next)
}

/// The inbox path: `lynx-share-<pid>` on Windows, else a file in `XDG_RUNTIME_DIR` (when it is an absolute, existing
/// folder) or `/tmp`.
pub fn inbox_name(windows: bool, pid: i32, uid: u32, xdg_runtime: Option<&Path>) -> PathBuf {
    if windows {
        return PathBuf::from(format!("lynx-share-{pid}"));
    }
    let dir = match xdg_runtime {
        Some(d) if d.is_absolute() && d.is_dir() => d.to_path_buf(),
        _ => PathBuf::from("/tmp"),
    };
    dir.join(format!("lynx-share-{uid}-{pid}.inbox"))
}

/// One message: `<verb> <from pid>[ <argument>]`, one line, at most [`MAX_LINE`] bytes before the newline, the
/// argument's line breaks turned into spaces.
pub fn message(verb: &str, from: i32, argument: &str) -> String {
    let mut line = format!("{verb} {from}");
    if !argument.is_empty() {
        let cleaned: String = argument.chars().map(|c| if c == '\r' || c == '\n' { ' ' } else { c }).collect();
        line.push(' ');
        line.push_str(&cleaned);
    }
    let mut line: String = line.chars().take(MAX_LINE).collect();
    line.push('\n');
    line
}

/// A received line back into its parts. `None` when it is not one of ours (no verb, or no sender).
pub fn parse_message(line: &str) -> Option<(&str, i32, &str)> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let (verb, rest) = line.split_once(' ')?;
    let (from, argument) = rest.split_once(' ').unwrap_or((rest, ""));
    let from: i32 = from.parse().ok()?;
    (!verb.is_empty() && from > 0).then_some((verb, from, argument))
}

/// The other live windows, oldest first. An entry whose process is gone (or whose inbox is) is dropped by the host.
pub fn others(entries: &[Entry], me: i32, alive: impl Fn(i32) -> bool, inbox_there: impl Fn(&Entry) -> bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = entries
        .iter()
        .filter(|e| e.pid > 0 && e.pid != me && alive(e.pid) && inbox_there(e))
        .cloned()
        .collect();
    out.sort_by_key(|e| e.started);
    out
}

/// Whether the cross-window registry runs: off in test runs unless `LYNX_WINDOWS=1`.
pub fn enabled(test_mode: bool, env: Option<&str>) -> bool {
    !test_mode || env == Some("1")
}

/// Whether a message can be delivered to the entry at all.
pub fn deliverable(entry: &Entry) -> bool {
    !entry.inbox.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn messages_round_trip_one_line() {
        let m = message("activate", 42, "hello");
        assert_eq!(m, "activate 42 hello\n");
        assert_eq!(parse_message(&m), Some(("activate", 42, "hello")));
        assert_eq!(parse_message(&message("bye", 7, "")), Some(("bye", 7, "")));
        // line breaks in the argument never break the line
        assert_eq!(message("open", 1, "a\r\nb"), "open 1 a  b\n");
        assert_eq!(parse_message("nonsense"), None);
        assert_eq!(parse_message("verb 0 x"), None);
        assert_eq!(parse_message("verb notanumber x"), None);
        // capped at MAX_LINE + the newline
        let long = message("v", 1, &"x".repeat(1000));
        assert_eq!(long.len(), MAX_LINE + 1);
    }

    #[test]
    fn update_keeps_the_identity_fields() {
        let me = Entry { pid: 3, inbox: "in".into(), started: 10, project: "a".into(), ..Default::default() };
        let next = Entry { pid: 99, inbox: "other".into(), started: 20, project: "b".into(), ..Default::default() };
        let changed = update(&me, next).unwrap();
        assert_eq!((changed.pid, changed.inbox.as_str(), changed.started), (3, "in", 10));
        assert_eq!(changed.project, "b");
        assert_eq!(update(&me, me.clone()), None);
        assert!(same(&me, &Entry { started: 99, ..me.clone() }));
    }

    #[test]
    fn inbox_names() {
        assert_eq!(inbox_name(true, 5, 1000, None), PathBuf::from("lynx-share-5"));
        assert_eq!(inbox_name(false, 5, 1000, None), PathBuf::from("/tmp/lynx-share-1000-5.inbox"));
        let tmp = std::env::temp_dir();
        assert_eq!(
            inbox_name(false, 5, 1000, Some(tmp.as_path())),
            tmp.join("lynx-share-1000-5.inbox")
        );
        // a relative or missing folder is not used
        assert_eq!(inbox_name(false, 5, 1000, Some(Path::new("relative"))), PathBuf::from("/tmp/lynx-share-1000-5.inbox"));
    }

    #[test]
    fn others_are_live_and_oldest_first() {
        let entries = [
            Entry { pid: 2, started: 20, inbox: "i2".into(), ..Default::default() },
            Entry { pid: 1, started: 10, inbox: "i1".into(), ..Default::default() },
            Entry { pid: 3, started: 30, inbox: String::new(), ..Default::default() }, // no inbox
            Entry { pid: 4, started: 40, inbox: "i4".into(), ..Default::default() },     // dead
            Entry { pid: 5, started: 50, inbox: "i5".into(), ..Default::default() },     // me
        ];
        let list = others(&entries, 5, |p| p != 4, deliverable);
        assert_eq!(list.iter().map(|e| e.pid).collect::<Vec<_>>(), [1, 2]);
        assert!(enabled(false, None));
        assert!(!enabled(true, None));
        assert!(enabled(true, Some("1")));
    }
}

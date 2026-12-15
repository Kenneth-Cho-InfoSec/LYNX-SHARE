//! The parent-side session naming and plugin-creation decisions of `engine/PluginSandbox.cpp`:
//! `SandboxSession`'s shared-memory base name (`"LYNX-sandbox-<pid>-<n>"`, a process-wide counter
//! whose first value is 1) and the error strings / watch decision of `createSandboxedPlugin`.
//!
//! The session / process objects themselves live in `lynx-bridge` (`parent::SandboxSession` takes
//! the base name as a parameter); this is the naming the caller passes it, and the pure choices
//! `createSandboxedPlugin` makes around them.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

/// `SandboxSession`'s base name: `"LYNX-sandbox-" + pid + "-" + counter`.
pub fn session_base_name(pid: i32, counter: i32) -> String {
    format!("LYNX-sandbox-{pid}-{counter}")
}

/// The C++'s `static std::atomic<int> counter`: `++counter` per session, so the first name ends
/// in `-1` and no name is reused while this process lives.
#[derive(Debug, Default)]
pub struct SessionNameFactory {
    counter: AtomicI32,
}

impl SessionNameFactory {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next session's base name for `pid` (the counter's pre-incremented value).
    pub fn next_for_pid(&self, pid: i32) -> String {
        // wrapping: the C++ counter is a plain int; wrapping keeps the names distinct past i32::MAX
        // instead of the C++'s signed-overflow undefined behaviour.
        let n = self.counter.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        session_base_name(pid, n)
    }

    /// The next session's base name for this process (`GetCurrentProcessId` / `getpid`).
    pub fn next(&self) -> String {
        self.next_for_pid(std::process::id() as i32)
    }
}

fn global_factory() -> &'static SessionNameFactory {
    static FACTORY: OnceLock<SessionNameFactory> = OnceLock::new();
    FACTORY.get_or_init(SessionNameFactory::new)
}

/// The next session name from the process-wide counter (`SandboxSession`'s static).
pub fn next_session_name() -> String {
    global_factory().next()
}

/// `createSandboxedPlugin`: a 32-bit plugin whose bridge executable is missing.
pub const BRIDGE32_MISSING_ERROR: &str = "a 32-bit plugin, and the 32-bit bridge (LYNX-bridge32.exe) is missing";

/// `createSandboxedPlugin`: the child process would not start.
pub fn start_error(bridged32: bool) -> &'static str {
    if bridged32 {
        "could not start the 32-bit bridge (LYNX-bridge32.exe)"
    } else {
        "could not start the plugin process"
    }
}

/// `createSandboxedPlugin`: the session's shared memory could not be created (`!session->ready()`).
pub const SHARED_MEMORY_ERROR: &str = "shared memory unavailable";

/// `createSandboxedPlugin`: the `open` reply decides the error - a missing/invalid reply means the
/// child never answered; a failed reply carries the child's own `error` string.
pub fn open_error(reply_error: Option<&str>) -> String {
    match reply_error {
        Some(error) => error.to_owned(),
        None => "the plugin process did not respond".to_owned(),
    }
}

/// `createSandboxedPlugin`: watch the child when the `open` reply is valid and the process is
/// fresh or its pid is not known yet (`info.isValid() && (fresh || process->pid == 0)`).
pub fn should_watch_child(reply_valid: bool, fresh_process: bool, known_pid: i32) -> bool {
    reply_valid && (fresh_process || known_pid == 0)
}

/// `createSandboxedPlugin`'s `ask (open, 30000)`: the child gets half a minute to load a plugin.
pub const OPEN_TIMEOUT_MS: i32 = 30_000;

/// `RemotePlugin`'s state asks (`getState` / `setState`): ten seconds each.
pub const STATE_TIMEOUT_MS: i32 = 10_000;

/// `RemotePlugin::processBlock`'s block wait: half a second in real time (a healthy plugin answers
/// in well under one block), thirty seconds offline so an export waits for the plugin.
pub fn block_timeout_ms(non_realtime: bool) -> i32 {
    if non_realtime { 30_000 } else { 500 }
}

/// `createSandboxedPlugin`'s executable: the 32-bit bridge for a bridged plugin, this process's
/// own executable (in child mode) for every other.
pub fn create_executable<'a>(bridged32: bool, bridge_executable: &'a std::path::Path, current_executable: &'a std::path::Path) -> &'a std::path::Path {
    if bridged32 { bridge_executable } else { current_executable }
}

/// `createSandboxedPlugin`: only a bridged plugin's missing bridge is an error, before any
/// process or session is made.
pub fn bridge_missing_error(bridged32: bool, bridge_exists: bool) -> Option<&'static str> {
    (bridged32 && !bridge_exists).then_some(BRIDGE32_MISSING_ERROR)
}

/// `createSandboxedPlugin`'s reply reading: a valid `ok` reply is success (its `error` property,
/// if any, is never read); a valid failed reply carries the child's `error` string (empty when
/// the property is absent, as `info["error"].toString()` on a missing var); no valid reply at
/// all means the child never answered.
pub fn open_reply_error(reply_valid: bool, ok: bool, error: Option<&str>) -> Option<String> {
    if reply_valid && ok {
        None
    } else if reply_valid {
        Some(error.unwrap_or("").to_owned())
    } else {
        Some(open_error(None))
    }
}

/// `SandboxProcess::markDead`: a session is `alone` when it is the process's only plugin.
pub fn death_alone(plugin_count: usize) -> bool {
    plugin_count == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_name_is_the_pid_and_the_counter() {
        // SandboxSession: "LYNX-sandbox-" + String(pid) + "-" + String(++counter)
        assert_eq!(session_base_name(4242, 1), "LYNX-sandbox-4242-1");
        assert_eq!(session_base_name(0, 12), "LYNX-sandbox-0-12");
    }

    #[test]
    fn the_counter_starts_at_one_and_never_repeats() {
        let factory = SessionNameFactory::new();
        assert_eq!(factory.next_for_pid(7), "LYNX-sandbox-7-1");
        assert_eq!(factory.next_for_pid(7), "LYNX-sandbox-7-2");
        assert_eq!(factory.next_for_pid(9), "LYNX-sandbox-9-3"); // one counter for every pid
        // a second factory is a second process: it starts again at 1
        assert_eq!(SessionNameFactory::new().next_for_pid(7), "LYNX-sandbox-7-1");
    }

    #[test]
    fn concurrent_names_are_unique_and_contiguous() {
        let factory = std::sync::Arc::new(SessionNameFactory::new());
        let mut threads = Vec::new();
        for _ in 0..8 {
            let factory = std::sync::Arc::clone(&factory);
            threads.push(std::thread::spawn(move || (0..25).map(|_| factory.next_for_pid(1)).collect::<Vec<_>>()));
        }
        let mut counters: Vec<i32> = threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .map(|name| name.rsplit('-').next().unwrap().parse().unwrap())
            .collect();
        counters.sort_unstable();
        assert_eq!(counters, (1..=200).collect::<Vec<_>>());
    }

    #[test]
    fn the_process_wide_name_carries_this_pid() {
        let first = next_session_name();
        let prefix = format!("LYNX-sandbox-{}-", std::process::id());
        assert!(first.starts_with(&prefix), "{first}");
        let n: i32 = first[prefix.len()..].parse().unwrap();
        assert!(n >= 1);
        let second = next_session_name();
        let m: i32 = second[prefix.len()..].parse().unwrap();
        assert_eq!(m, n + 1);
    }

    #[test]
    fn the_creation_errors_are_the_cpp_strings() {
        assert_eq!(BRIDGE32_MISSING_ERROR, "a 32-bit plugin, and the 32-bit bridge (LYNX-bridge32.exe) is missing");
        assert_eq!(start_error(true), "could not start the 32-bit bridge (LYNX-bridge32.exe)");
        assert_eq!(start_error(false), "could not start the plugin process");
        assert_eq!(SHARED_MEMORY_ERROR, "shared memory unavailable");
        assert_eq!(open_error(None), "the plugin process did not respond");
        assert_eq!(open_error(Some("bad module")), "bad module");
        assert_eq!(open_error(Some("")), "");
    }

    #[test]
    fn the_child_is_watched_for_a_fresh_process_or_an_unknown_pid() {
        // info.isValid() && (fresh || process->pid == 0)
        for (valid, fresh, pid, expected) in [
            (true, true, 0, true),
            (true, true, 55, true), // fresh: watched even though a pid is known
            (true, false, 0, true), // joining: watched until a pid is known
            (true, false, 55, false), // joining a watched process: not watched twice
            (true, false, -1, false), // only pid 0 is "not known yet"
            (false, true, 0, false),
            (false, false, 0, false),
        ] {
            assert_eq!(should_watch_child(valid, fresh, pid), expected, "{valid} {fresh} {pid}");
        }
    }

    #[test]
    fn the_counter_wraps_past_i32_max_and_stays_distinct() {
        // documented deviation: the C++ ++counter is signed-overflow UB there; wrapping keeps
        // every name distinct instead of panicking in a debug build
        let factory = SessionNameFactory::new();
        factory.counter.store(i32::MAX, Ordering::Release);
        assert_eq!(factory.next_for_pid(7), "LYNX-sandbox-7--2147483648");
        assert_eq!(factory.next_for_pid(7), "LYNX-sandbox-7--2147483647");
    }

    #[test]
    fn a_death_is_alone_only_for_the_processes_only_plugin() {
        assert!(!death_alone(0));
        assert!(death_alone(1)); // sessions.size() == 1
        assert!(!death_alone(2));
    }

    #[test]
    fn the_timeouts_are_the_cpp_ones() {
        // ask(open, 30000); ask(getState/setState, 10000); runBlock(nonRealtime ? 30000 : 500)
        assert_eq!(OPEN_TIMEOUT_MS, 30_000);
        assert_eq!(STATE_TIMEOUT_MS, 10_000);
        assert_eq!(block_timeout_ms(false), 500);
        assert_eq!(block_timeout_ms(true), 30_000);
    }

    #[test]
    fn the_executable_and_missing_bridge_follow_the_bridged_flag() {
        // bridged32 ? bridge32Executable() : currentExecutableFile; the missing-bridge error
        // fires only for a bridged plugin whose bridge file is not there
        use std::path::Path;
        let bridge = Path::new("/opt/lynx/LYNX-bridge32.exe");
        let current = Path::new("/opt/lynx/LYNX");
        assert_eq!(create_executable(true, bridge, current), bridge);
        assert_eq!(create_executable(false, bridge, current), current);
        assert_eq!(bridge_missing_error(true, false), Some(BRIDGE32_MISSING_ERROR));
        assert_eq!(bridge_missing_error(true, true), None);
        assert_eq!(bridge_missing_error(false, false), None);
        assert_eq!(bridge_missing_error(false, true), None);
    }

    #[test]
    fn the_open_reply_error_reads_the_reply_as_the_cpp_does() {
        // info.isValid() && (bool) info["ok"] is success; else the error is info["error"].toString()
        // (empty when absent), or "did not respond" when there was no valid reply at all
        assert_eq!(open_reply_error(true, true, None), None);
        assert_eq!(open_reply_error(true, true, Some("ignored")), None);
        assert_eq!(open_reply_error(true, false, Some("bad module")), Some("bad module".to_owned()));
        assert_eq!(open_reply_error(true, false, None), Some(String::new()));
        assert_eq!(open_reply_error(false, true, Some("bad module")), Some("the plugin process did not respond".to_owned()));
        assert_eq!(open_reply_error(false, false, None), Some("the plugin process did not respond".to_owned()));
    }

    #[test]
    fn names_format_the_whole_int_range() {
        // juce::String (int) is the exact decimal, sign included
        assert_eq!(session_base_name(i32::MIN, i32::MAX), "LYNX-sandbox--2147483648-2147483647");
        assert_eq!(session_base_name(-1, -1), "LYNX-sandbox--1--1");
        assert_eq!(session_base_name(i32::MAX, 0), "LYNX-sandbox-2147483647-0");
    }
}

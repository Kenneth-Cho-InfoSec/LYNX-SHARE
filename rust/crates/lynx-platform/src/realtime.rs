//! Port of the portable state of `src/platform/LinuxRealtime.{h,cpp}`: the status of the audio thread's real-time
//! promotion, its Settings-page text and the one-time hint.
//!
//! Promoting a thread (SCHED_FIFO through RLIMIT_RTPRIO, then RealtimeKit, then the desktop portal) is OS code: it
//! needs sched/rlimit calls and libdbus, which this crate does not bind. The C++ does nothing of it off Linux.

/// The outcome for the device's audio thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// no audio thread seen yet
    #[default]
    Unknown,
    /// the driver's thread runs real-time already (PipeWire, JACK)
    AlreadyRealtime,
    /// SCHED_FIFO through RLIMIT_RTPRIO
    Direct,
    /// granted by RealtimeKit
    Rtkit,
    /// granted by the desktop portal
    Portal,
    /// none of them: the audio thread runs at normal priority
    Denied,
}

/// "rtkit (priority 20)"-style detail for the Settings page (empty for an unknown status).
pub fn describe(status: Status, priority: i32) -> String {
    match status {
        Status::AlreadyRealtime => format!("driver thread, SCHED_FIFO {priority}"),
        Status::Direct => format!("SCHED_FIFO {priority} (RLIMIT_RTPRIO)"),
        Status::Rtkit => format!("RealtimeKit, priority {priority}"),
        Status::Portal => format!("desktop portal, priority {priority}"),
        Status::Denied => "normal priority".to_owned(),
        Status::Unknown => String::new(),
    }
}

/// The one-time hint after a denial: true the first time it is asked in this installation. `flag_file` remembers it
/// ("shown\n"), as the C++ writes it with SafeWrite.
pub fn should_show_hint(status: Status, flag_file: &std::path::Path) -> std::io::Result<bool> {
    if status != Status::Denied || flag_file.is_file() {
        return Ok(false);
    }
    if let Some(parent) = flag_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(flag_file, b"shown\n")?;
    Ok(true)
}

/// A promotion's answer: the status and the priority actually granted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Promotion {
    pub status: Status,
    pub priority: i32,
}

/// The `MaxRealtimePriority` value in a `dbus-send` reply ("variant int32 20", "variant uint32 20").
pub fn parse_max_priority(reply: &str) -> Option<i32> {
    let at = reply.find("variant")?;
    let rest = reply[at + "variant".len()..].trim_start();
    let mut it = rest.split_whitespace();
    let _kind = it.next()?;
    it.next()?.parse::<i32>().ok()
}

/// RLIMIT_RTTIME, which RealtimeKit requires of a process whose threads ask for real-time (a runaway thread could
/// freeze the machine); what the caller allows, as PipeWire sets it. Linux only.
#[cfg(target_os = "linux")]
pub fn limit_rt_time(max_microseconds: i64) {
    if max_microseconds <= 0 {
        return;
    }
    // SAFETY: getrlimit / setrlimit only read and write the rlimit struct passed to them.
    unsafe {
        let mut rl: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_RTTIME, &mut rl) != 0 {
            return;
        }
        let limit = max_microseconds as libc::rlim_t;
        if rl.rlim_max == libc::RLIM_INFINITY || rl.rlim_max > limit {
            rl.rlim_max = limit;
        }
        rl.rlim_cur = rl.rlim_max;
        libc::setrlimit(libc::RLIMIT_RTTIME, &rl);
    }
}

/// LYNX_NO_RT turns promotion off.
pub fn disabled() -> bool {
    std::env::var_os("LYNX_NO_RT").is_some_and(|v| !v.is_empty())
}

/// Promotes thread `tid` to real-time: SCHED_FIFO through RLIMIT_RTPRIO, else RealtimeKit, else the desktop portal.
/// Real on Linux (sched / rlimit, and `dbus-send` for the two D-Bus services when it is installed); elsewhere it
/// answers Unknown, as the C++ does nothing there.
pub fn promote_thread(tid: i32, wanted: i32) -> Promotion {
    if disabled() {
        return Promotion { status: Status::Denied, priority: 0 };
    }
    #[cfg(target_os = "linux")]
    {
        return linux::promote(tid, wanted);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (tid, wanted);
        Promotion { status: Status::Unknown, priority: 0 }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{parse_max_priority, Promotion, Status};

    const SCHED_RESET_ON_FORK: libc::c_int = 0x4000_0000;

    fn dbus_send(bus: &str, dest: &str, path: &str, method: &str, args: &[String]) -> Option<String> {
        let out = std::process::Command::new("dbus-send")
            .arg(format!("--{bus}"))
            .arg("--print-reply")
            .arg(format!("--dest={dest}"))
            .arg(path)
            .arg(method)
            .args(args)
            .output()
            .ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn property(bus: &str, dest: &str, path: &str, iface: &str, name: &str) -> Option<i32> {
        let reply = dbus_send(
            bus,
            dest,
            path,
            "org.freedesktop.DBus.Properties.Get",
            &[format!("string:{iface}"), format!("string:{name}")],
        )?;
        parse_max_priority(&reply)
    }

    fn via_rtkit(tid: i32, wanted: i32) -> Option<i32> {
        const DEST: &str = "org.freedesktop.RealtimeKit1";
        const PATH: &str = "/org/freedesktop/RealtimeKit1";
        let max = property("system", DEST, PATH, DEST, "MaxRealtimePriority").unwrap_or(20);
        if max <= 0 {
            return None;
        }
        let usec = property("system", DEST, PATH, DEST, "RTTimeUSecMax").unwrap_or(200_000);
        super::limit_rt_time(usec as i64);
        let priority = wanted.clamp(1, max);
        dbus_send("system", DEST, PATH, &format!("{DEST}.MakeThreadRealtime"), &[format!("uint64:{tid}"), format!("uint32:{priority}")])?;
        Some(priority)
    }

    fn via_portal(tid: i32, wanted: i32) -> Option<i32> {
        const DEST: &str = "org.freedesktop.portal.Desktop";
        const PATH: &str = "/org/freedesktop/portal/desktop";
        const IFACE: &str = "org.freedesktop.portal.Realtime";
        let max = property("session", DEST, PATH, IFACE, "MaxRealtimePriority").unwrap_or(0);
        if max <= 0 {
            return None;
        }
        let usec = property("session", DEST, PATH, IFACE, "RTTimeUSecMax").unwrap_or(200_000);
        super::limit_rt_time(usec as i64);
        let priority = wanted.clamp(1, max);
        dbus_send(
            "session",
            DEST,
            PATH,
            &format!("{IFACE}.MakeThreadRealtimeWithPID"),
            &[format!("uint64:{}", std::process::id()), format!("uint64:{tid}"), format!("uint32:{priority}")],
        )?;
        Some(priority)
    }

    pub fn promote(tid: i32, wanted: i32) -> Promotion {
        // SAFETY: sched_get*/sched_set* and getrlimit only read and write the values passed in.
        unsafe {
            let policy = libc::sched_getscheduler(tid) & !SCHED_RESET_ON_FORK;
            if policy == libc::SCHED_FIFO || policy == libc::SCHED_RR {
                let mut p: libc::sched_param = std::mem::zeroed();
                libc::sched_getparam(tid, &mut p);
                return Promotion { status: Status::AlreadyRealtime, priority: p.sched_priority };
            }
            if policy < 0 {
                return Promotion { status: Status::Unknown, priority: 0 };
            }
            let mut rl: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_RTPRIO, &mut rl) == 0 && rl.rlim_cur > 0 {
                let max = libc::sched_get_priority_max(libc::SCHED_FIFO);
                let mut p: libc::sched_param = std::mem::zeroed();
                p.sched_priority = wanted.clamp(1, (rl.rlim_cur as i32).min(max));
                if libc::sched_setscheduler(tid, libc::SCHED_FIFO | SCHED_RESET_ON_FORK, &p) == 0 {
                    return Promotion { status: Status::Direct, priority: p.sched_priority };
                }
            }
        }
        let sandboxed = std::path::Path::new("/.flatpak-info").exists();
        if sandboxed {
            if let Some(priority) = via_portal(tid, wanted) {
                return Promotion { status: Status::Portal, priority };
            }
        }
        if let Some(priority) = via_rtkit(tid, wanted) {
            return Promotion { status: Status::Rtkit, priority };
        }
        if !sandboxed {
            if let Some(priority) = via_portal(tid, wanted) {
                return Promotion { status: Status::Portal, priority };
            }
        }
        Promotion { status: Status::Denied, priority: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_text() {
        assert_eq!(describe(Status::AlreadyRealtime, 70), "driver thread, SCHED_FIFO 70");
        assert_eq!(describe(Status::Direct, 20), "SCHED_FIFO 20 (RLIMIT_RTPRIO)");
        assert_eq!(describe(Status::Rtkit, 20), "RealtimeKit, priority 20");
        assert_eq!(describe(Status::Portal, 10), "desktop portal, priority 10");
        assert_eq!(describe(Status::Denied, 0), "normal priority");
        assert_eq!(describe(Status::Unknown, 0), "");
    }

    #[test]
    fn dbus_replies() {
        assert_eq!(parse_max_priority("method return\n   variant       int32 20\n"), Some(20));
        assert_eq!(parse_max_priority("variant uint32 70"), Some(70));
        assert_eq!(parse_max_priority("no variant here"), None);
        assert_eq!(parse_max_priority("variant int32 nope"), None);
        assert!(!disabled() || std::env::var_os("LYNX_NO_RT").is_some());
    }

    #[test]
    fn the_hint_is_shown_once() {
        let folder = std::env::temp_dir().join(format!("lynx-rt-hint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let flag = folder.join("rt-hint.txt");
        assert!(!should_show_hint(Status::Rtkit, &flag).unwrap());
        assert!(!should_show_hint(Status::Unknown, &flag).unwrap());
        assert!(!flag.exists());
        assert!(should_show_hint(Status::Denied, &flag).unwrap());
        assert!(flag.is_file());
        assert!(!should_show_hint(Status::Denied, &flag).unwrap());
        let _ = std::fs::remove_dir_all(&folder);
    }
}

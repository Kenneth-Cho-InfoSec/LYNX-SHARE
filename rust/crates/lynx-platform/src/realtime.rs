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

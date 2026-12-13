//! Remote-control startup state. Port of the opt-in switch and discovery path of
//! `src/engine/RemoteControl.cpp` and `src/ui/RemoteControlSettings.cpp`.
//!
//! Boundary: the listener itself (loopback TCP server, discovery record; see
//! `docs/REMOTE_CONTROL.md`) lives in `runtime` (`RemoteListener` over a `SongHost`). The CLI's
//! `start` still reports `Unavailable`: the headless import exits after its summary.

use std::path::{Path, PathBuf};

/// What the environment and the saved setting ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    /// `LYNX_CONTROL_DISCOVERY` (absolute), else the settings folder's `control/connection.json`.
    pub discovery: PathBuf,
    /// A rejected `LYNX_CONTROL_DISCOVERY` (the C++ app logs it and does not start the listener).
    pub error: Option<String>,
}

/// The listener's state in this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    /// Requested, but there is no engine/UI to control here.
    Unavailable,
}

/// Read the switch and the discovery path. `settings` is LYNX's settings folder.
pub fn config(env: impl Fn(&str) -> Option<String>, settings: &Path, demo: bool) -> Config {
    let forced = env("LYNX_CONTROL_ENABLED").unwrap_or_default();
    let forced = forced.trim().to_owned();
    let saved = std::fs::read_to_string(settings.join("remote-control.txt")).unwrap_or_default();
    let enabled = demo || if !forced.is_empty() { forced == "1" } else { saved.trim() == "1" };

    let mut c = Config {
        enabled,
        discovery: settings.join("control").join("connection.json"),
        error: None,
    };
    if let Some(override_path) = env("LYNX_CONTROL_DISCOVERY") {
        if override_path.trim().is_empty() {
            // nothing
        } else if Path::new(override_path.trim()).is_absolute() {
            c.discovery = PathBuf::from(override_path.trim());
        } else {
            c.error = Some("LYNX_CONTROL_DISCOVERY must be an absolute path".into());
        }
    }
    c
}

/// Start the listener. There is none in the headless port.
pub fn start(c: &Config) -> State {
    if c.enabled { State::Unavailable } else { State::Off }
}

pub fn status_text(state: &State) -> &'static str {
    match state {
        State::Off => "Remote control is off.",
        State::Unavailable => {
            "Remote control is not available in the headless port (no engine or user interface to control)."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn switch_and_discovery() {
        let settings = Path::new("/tmp/lynx-settings");
        let off = config(env_of(&[]), settings, false);
        assert!(!off.enabled);
        assert_eq!(off.discovery, settings.join("control/connection.json"));
        assert_eq!(start(&off), State::Off);

        let on = config(env_of(&[("LYNX_CONTROL_ENABLED", " 1 ")]), settings, false);
        assert!(on.enabled);
        assert_eq!(start(&on), State::Unavailable);

        let demo = config(env_of(&[]), settings, true);
        assert!(demo.enabled);

        let custom = config(env_of(&[("LYNX_CONTROL_ENABLED", "1"), ("LYNX_CONTROL_DISCOVERY", "/tmp/x.json")]), settings, false);
        assert_eq!(custom.discovery, PathBuf::from("/tmp/x.json"));

        let relative = config(env_of(&[("LYNX_CONTROL_DISCOVERY", "x.json")]), settings, false);
        assert!(relative.error.is_some());
        assert_eq!(relative.discovery, settings.join("control/connection.json"));
    }

    #[test]
    fn status_texts() {
        assert!(status_text(&State::Off).contains("off"));
        assert!(status_text(&State::Unavailable).contains("not available"));
    }
}

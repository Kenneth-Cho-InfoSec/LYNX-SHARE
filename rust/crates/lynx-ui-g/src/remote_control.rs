//! Remote control's settings and status. Port of `src/ui/RemoteControlSettings.cpp`; the settings file
//! and the change notification are a host.

pub const STATUS_ACTIVE: &str = "Remote control active — local clients can read and edit this project.";
pub const STATUS_COULD_NOT_START: &str = "Remote control could not start. Disable and re-enable to retry.";
pub const STATUS_OFF: &str = "Remote control is off.";
pub const STATUS_SAVE_FAILED: &str = "The remote control setting could not be saved.";

/// What the remote-control settings read and write outside.
pub trait RemoteControlHost {
    /// The saved setting file's text ("1\n" on).
    fn load_setting(&mut self) -> String;
    /// Writes it; false when it could not be saved.
    fn save_setting(&mut self, text: &str) -> bool;
    /// The app's enable/disable of the local API (the engine's).
    fn apply_enabled(&mut self, enabled: bool);
}

/// The state between calls: the setting once read, the API's running state and the last detail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteControlState {
    /// the setting once read: None until the first `enabled`
    pub requested: Option<bool>,
    pub running: bool,
    pub detail: String,
}

impl RemoteControlState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the local API is wanted: a demo run always, else `LYNX_CONTROL_ENABLED`, else the saved file.
    pub fn enabled(&mut self, demo: bool, forced: Option<&str>, host: &mut impl RemoteControlHost) -> bool {
        if demo {
            return true;
        }
        if self.requested.is_none() {
            let forced = forced.map(str::trim).unwrap_or("");
            self.requested = Some(if !forced.is_empty() {
                forced == "1"
            } else {
                host.load_setting().trim() == "1"
            });
        }
        self.requested.unwrap_or(false)
    }

    /// The line the settings row shows.
    pub fn status(&self) -> &str {
        if !self.detail.is_empty() {
            return &self.detail;
        }
        if self.running {
            STATUS_ACTIVE
        } else if self.requested.unwrap_or(false) {
            STATUS_COULD_NOT_START
        } else {
            STATUS_OFF
        }
    }

    pub fn set_runtime_status(&mut self, running: bool, detail: &str) {
        self.running = running;
        self.detail = detail.to_string();
    }

    /// The switch: saves the setting, then enables or disables the API. A failed save while switching off
    /// still leaves it off; a failed save while switching on keeps the old state and says why.
    pub fn set_enabled(&mut self, host: &mut impl RemoteControlHost, on: bool, demo: bool, forced: Option<&str>) {
        if on == self.enabled(demo, forced, host) {
            return;
        }
        if !host.save_setting(if on { "1\n" } else { "0\n" }) {
            if !on {
                self.requested = Some(false);
                host.apply_enabled(false);
            }
            self.detail = STATUS_SAVE_FAILED.to_string();
            return;
        }
        self.requested = Some(on);
        self.detail.clear();
        host.apply_enabled(on);
    }

    /// The API stopped (app shutdown): it is not running and nothing is applied.
    pub fn shutdown(&mut self) {
        self.running = false;
    }
}

/// The record the running API writes for local clients (`control/connection.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionRecord {
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub token: String,
    pub pid: i64,
    pub app_version: String,
}

impl ConnectionRecord {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"protocol\":{},\"host\":{},\"port\":{},\"token\":{},\"pid\":{},\"appVersion\":{}}}",
            json_string(&self.protocol),
            json_string(&self.host),
            self.port,
            json_string(&self.token),
            self.pid,
            json_string(&self.app_version)
        )
    }

    pub fn from_json(text: &str) -> Option<Self> {
        Some(ConnectionRecord {
            protocol: json_field(text, "protocol")?,
            host: json_field(text, "host")?,
            port: json_field(text, "port")?.parse().ok()?,
            token: json_field(text, "token")?,
            pid: json_field(text, "pid")?.parse().ok()?,
            app_version: json_field(text, "appVersion").unwrap_or_default(),
        })
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A string or number member of a flat JSON object (enough for the record).
fn json_field(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("\"{key}\""))?;
    let rest = text[at + key.len() + 2..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(rest) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    } else {
        let end = rest.find([',', '}']).unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    }
}

/// What the running app lends the API: the server itself is ported in `lynx-app` / `lynx-engine-j`.
pub trait RemoteServerHost {
    /// Creates the loopback listener; true when it is active.
    fn start_server(&mut self, enabled: bool) -> bool;
    fn stop_server(&mut self);
    fn write_discovery(&mut self, path: &str, json: &str) -> bool;
    /// Removes the record only when it still has this run's token.
    fn remove_discovery_if_owned(&mut self, path: &str, token: &str);
    fn set_runtime_status(&mut self, active: bool, detail: &str);
}

/// The API's start and stop, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceState {
    pub active: bool,
    pub port: u16,
    pub token: String,
    pub discovery_path: String,
    pub detail: String,
}

/// Start: read the setting, create the listener, write the record, publish the status. Returns the
/// record written (None when off or when the server could not start).
pub fn startup(
    state: &mut RemoteControlState,
    service: &mut ServiceState,
    host: &mut impl RemoteServerHost,
    settings_host: &mut impl RemoteControlHost,
    demo: bool,
    forced: Option<&str>,
    discovery_path: &str,
    record: &ConnectionRecord,
) -> Option<String> {
    let enabled = state.enabled(demo, forced, settings_host);
    let active = host.start_server(enabled);
    service.active = active;
    if active {
        service.token = record.token.clone();
        service.port = record.port;
        service.discovery_path = discovery_path.to_string();
        let json = record.to_json();
        if !host.write_discovery(discovery_path, &json) {
            state.set_runtime_status(true, "The remote control record could not be written.");
            host.set_runtime_status(true, "The remote control record could not be written.");
            return None;
        }
        state.set_runtime_status(true, "");
        host.set_runtime_status(true, "");
        Some(json)
    } else {
        state.set_runtime_status(false, "");
        host.set_runtime_status(false, "");
        None
    }
}

/// Stop: the callback goes, the listener stops, the record is removed only if this run owns it.
pub fn shutdown(state: &mut RemoteControlState, service: &mut ServiceState, host: &mut impl RemoteServerHost) {
    host.stop_server();
    if !service.discovery_path.is_empty() {
        host.remove_discovery_if_owned(&service.discovery_path, &service.token);
    }
    service.active = false;
    state.shutdown();
    host.set_runtime_status(false, "");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Host {
        file: String,
        saves: Vec<String>,
        fail_save: bool,
        applied: Vec<bool>,
    }

    impl RemoteControlHost for Host {
        fn load_setting(&mut self) -> String {
            self.file.clone()
        }
        fn save_setting(&mut self, text: &str) -> bool {
            self.saves.push(text.to_string());
            if self.fail_save {
                return false;
            }
            self.file = text.to_string();
            true
        }
        fn apply_enabled(&mut self, enabled: bool) {
            self.applied.push(enabled);
        }
    }

    #[test]
    fn enabled_reads_demo_then_override_then_the_file_once() {
        let mut h = Host { file: "1\n".into(), ..Default::default() };
        let mut s = RemoteControlState::new();
        assert!(s.enabled(false, None, &mut h)); // the file says on
        h.file = "0\n".into(); // read once: the cached value stays
        assert!(s.enabled(false, None, &mut h));
        assert!(s.enabled(true, Some("0"), &mut h)); // --demo drives LYNX through the API
        let mut s = RemoteControlState::new();
        assert!(!s.enabled(false, Some("0"), &mut h)); // the environment wins
        let mut s = RemoteControlState::new();
        assert!(s.enabled(false, Some("1"), &mut h));
        let mut s = RemoteControlState::new();
        assert!(!s.enabled(false, None, &mut h)); // off by default
    }

    #[test]
    fn status_says_detail_then_running_then_enabled() {
        let mut s = RemoteControlState::new();
        assert_eq!(s.status(), STATUS_OFF);
        s.requested = Some(true);
        assert_eq!(s.status(), STATUS_COULD_NOT_START);
        s.set_runtime_status(true, "");
        assert_eq!(s.status(), STATUS_ACTIVE);
        s.set_runtime_status(true, "port 1234 busy");
        assert_eq!(s.status(), "port 1234 busy");
        s.set_runtime_status(false, "");
        s.requested = Some(false);
        assert_eq!(s.status(), STATUS_OFF);
    }

    #[test]
    fn switching_saves_then_applies() {
        let mut h = Host::default();
        let mut s = RemoteControlState::new();
        s.set_enabled(&mut h, true, false, None);
        assert_eq!(h.saves, ["1\n"]);
        assert_eq!(h.applied, [true]);
        assert_eq!(s.requested, Some(true));
        assert!(s.detail.is_empty());
        // already on: nothing
        s.set_enabled(&mut h, true, false, None);
        assert_eq!(h.saves.len(), 1);
        s.set_enabled(&mut h, false, false, None);
        assert_eq!(h.saves, ["1\n", "0\n"]);
        assert_eq!(h.applied, [true, false]);
    }

    #[test]
    fn a_failed_save_leaves_off_off_and_on_on() {
        let mut h = Host { fail_save: true, ..Default::default() };
        let mut s = RemoteControlState::new();
        s.set_enabled(&mut h, true, false, None);
        assert_eq!(s.requested, Some(false)); // still off
        assert!(h.applied.is_empty());
        assert_eq!(s.status(), STATUS_SAVE_FAILED);
        // switching off when it was on: it goes off anyway, and says the save failed
        let mut h = Host { file: "1\n".into(), fail_save: true, ..Default::default() };
        let mut s = RemoteControlState::new();
        assert!(s.enabled(false, None, &mut h));
        s.set_enabled(&mut h, false, false, None);
        assert_eq!(s.requested, Some(false));
        assert_eq!(h.applied, [false]);
        assert_eq!(s.status(), STATUS_SAVE_FAILED);
    }

    #[test]
    fn shutdown_stops_it() {
        let mut s = RemoteControlState::new();
        s.set_runtime_status(true, "");
        s.shutdown();
        assert!(!s.running);
    }

    // --- the discovery record and the start/stop order -----------------------------------------

    #[test]
    fn the_connection_record_round_trips() {
        let r = ConnectionRecord {
            protocol: "lynx-remote/1".into(),
            host: "127.0.0.1".into(),
            port: 54321,
            token: "a-b_c".into(),
            pid: 4242,
            app_version: "0.1.34".into(),
        };
        let json = r.to_json();
        assert!(json.starts_with("{\"protocol\":\"lynx-remote/1\",\"host\":\"127.0.0.1\",\"port\":54321"));
        assert_eq!(ConnectionRecord::from_json(&json), Some(r));
        // a missing member is no record; a missing appVersion is empty
        assert_eq!(ConnectionRecord::from_json("{}"), None);
        assert_eq!(ConnectionRecord::from_json("{\"protocol\":\"p\",\"host\":\"h\",\"port\":1,\"token\":\"t\",\"pid\":2}").unwrap().app_version, "");
        // strings are escaped
        let odd = ConnectionRecord { token: "a\"b\\c\nd".into(), port: 7, ..Default::default() };
        assert_eq!(ConnectionRecord::from_json(&odd.to_json()).unwrap().token, odd.token);
    }

    #[derive(Default)]
    struct Server {
        calls: Vec<String>,
        active: bool,
        write_ok: bool,
    }

    impl RemoteServerHost for Server {
        fn start_server(&mut self, enabled: bool) -> bool {
            self.calls.push(format!("start({enabled})"));
            self.active = enabled;
            enabled
        }
        fn stop_server(&mut self) {
            self.calls.push("stop".into());
            self.active = false;
        }
        fn write_discovery(&mut self, path: &str, json: &str) -> bool {
            self.calls.push(format!("write({path},{json})"));
            self.write_ok
        }
        fn remove_discovery_if_owned(&mut self, path: &str, token: &str) {
            self.calls.push(format!("remove({path},{token})"));
        }
        fn set_runtime_status(&mut self, active: bool, detail: &str) {
            self.calls.push(format!("status({active},{detail})"));
        }
    }

    fn record() -> ConnectionRecord {
        ConnectionRecord { port: 1234, token: "tok".into(), ..Default::default() }
    }

    #[test]
    fn startup_writes_the_record_only_when_the_server_runs() {
        let mut state = RemoteControlState::new();
        let mut service = ServiceState::default();
        let mut host = Server { write_ok: true, ..Default::default() };
        let mut settings = Host { file: "1\n".into(), ..Default::default() };
        let json = startup(&mut state, &mut service, &mut host, &mut settings, false, None, "/s/control/connection.json", &record());
        assert_eq!(json, Some(record().to_json()));
        assert!(service.active);
        assert_eq!(service.token, "tok");
        assert_eq!(service.port, 1234);
        assert_eq!(host.calls[0], "start(true)");
        assert!(host.calls[1].starts_with("write(/s/control/connection.json,"));
        assert_eq!(host.calls.last().unwrap(), "status(true,)");
        // off: the listener is asked for nothing, no record, no status
        let mut state = RemoteControlState::new();
        let mut service = ServiceState::default();
        let mut host = Server { write_ok: true, ..Default::default() };
        let mut settings = Host { file: "0\n".into(), ..Default::default() };
        assert_eq!(startup(&mut state, &mut service, &mut host, &mut settings, false, None, "/s/c.json", &record()), None);
        assert_eq!(host.calls, ["start(false)", "status(false,)"]);
        // the record can't be written: active, but the status says so and no record returns
        let mut state = RemoteControlState::new();
        let mut service = ServiceState::default();
        let mut host = Server { write_ok: false, ..Default::default() };
        let mut settings = Host { file: "1\n".into(), ..Default::default() };
        assert_eq!(startup(&mut state, &mut service, &mut host, &mut settings, false, None, "/s/c.json", &record()), None);
        assert!(host.calls.iter().any(|c| c.contains("status(true,The remote control record could not be written.)")));
        // --demo needs no setting
        let mut state = RemoteControlState::new();
        let mut service = ServiceState::default();
        let mut host = Server { write_ok: true, ..Default::default() };
        let mut settings = Host::default();
        assert!(startup(&mut state, &mut service, &mut host, &mut settings, true, None, "/s/c.json", &record()).is_some());
        assert_eq!(settings.saves.len(), 0);
    }

    #[test]
    fn shutdown_stops_then_removes_only_its_own_record() {
        let mut state = RemoteControlState::new();
        state.set_runtime_status(true, "");
        let mut service = ServiceState { active: true, discovery_path: "/s/c.json".into(), token: "tok".into(), ..Default::default() };
        let mut host = Server::default();
        shutdown(&mut state, &mut service, &mut host);
        assert_eq!(host.calls, ["stop", "remove(/s/c.json,tok)", "status(false,)"]);
        assert!(!service.active);
        assert!(!state.running);
        // nothing was started: no record to remove
        let mut host = Server::default();
        let mut service = ServiceState::default();
        shutdown(&mut state, &mut service, &mut host);
        assert_eq!(host.calls, ["stop", "status(false,)"]);
    }
}

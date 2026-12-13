//! The runtime services that can exist without a GUI, behind small traits.
//!
//! Ported from the entry point's surroundings: the audio device, plugin hosting, remote control,
//! crash guard, update helper and live session. What needs a window, an audio engine or OS
//! installer glue is an explicit `Unavailable` error, never a silent success.

use std::path::{Path, PathBuf};

use crate::{LiveOptions, LiveSessionState};

/// What a service can say about itself in this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Ready,
    Unavailable(String),
}

pub trait AudioDevice {
    fn describe(&self) -> String;
    fn open(&mut self) -> Result<(), String>;
    fn close(&mut self);
    fn is_open(&self) -> bool;
    /// The devices this backend can see (no device is opened to list them).
    fn devices(&self) -> Vec<AudioDeviceInfo> {
        enumerate_audio_devices()
    }
}

/// One enumerated device, as the `--devices` report shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// `alsa-card`, `alsa-playback`, `alsa-capture`, `alsa-midi`, `alsa-control`, `pipewire`, `pulseaudio`.
    pub kind: &'static str,
    pub name: String,
    /// The device node or socket the name was read from, when there is one.
    pub path: String,
}

impl AudioDeviceInfo {
    fn line(&self) -> String {
        if self.path.is_empty() {
            format!("{}={}", self.kind, self.name)
        } else {
            format!("{}={} ({})", self.kind, self.name, self.path)
        }
    }
}

/// The cards of an ALSA `/proc/asound/cards` text: `id` and the long name of each.
pub fn parse_alsa_cards(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        // " 0 [PCH            ]: HDA-Intel - HDA Intel PCH"
        if line.is_empty() || line.starts_with('-') {
            continue;
        }
        let Some(bracket) = line.find('[') else { continue };
        let Some(close) = line[bracket..].find(']') else { continue };
        let id = line[..bracket].split_whitespace().last().unwrap_or_default().to_owned();
        let long = line[bracket + close + 1..].trim().trim_start_matches(':').trim().to_owned();
        let long = long.split(" - ").nth(1).unwrap_or(&long).trim().to_owned();
        if !id.is_empty() {
            out.push((id, long));
        }
    }
    out
}

/// What a `/dev/snd` node name is: playback/capture PCM, raw MIDI, a control device, the timer.
pub fn classify_snd_node(name: &str) -> Option<&'static str> {
    if let Some(rest) = name.strip_prefix("pcmC") {
        // pcmC<card>D<device><p|c>
        if rest.ends_with('p') {
            Some("alsa-playback")
        } else if rest.ends_with('c') {
            Some("alsa-capture")
        } else {
            Some("alsa-pcm")
        }
    } else if name.starts_with("midiC") {
        Some("alsa-midi")
    } else if name.starts_with("controlC") {
        Some("alsa-control")
    } else if name == "timer" {
        Some("alsa-timer")
    } else {
        None
    }
}

/// Every audio/MIDI device Linux exposes without opening one: ALSA cards and their nodes, and
/// whether a PipeWire/PulseAudio socket is there to serve them.
pub fn enumerate_audio_devices() -> Vec<AudioDeviceInfo> {
    let mut out = Vec::new();
    if let Ok(cards) = std::fs::read_to_string("/proc/asound/cards") {
        for (id, long) in parse_alsa_cards(&cards) {
            out.push(AudioDeviceInfo { kind: "alsa-card", name: format!("{id}: {long}"), path: format!("/proc/asound/card{id}") });
        }
    }
    if let Ok(entries) = std::fs::read_dir("/dev/snd") {
        let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            if let Some(kind) = classify_snd_node(&name) {
                out.push(AudioDeviceInfo { kind, name: name.clone(), path: format!("/dev/snd/{name}") });
            }
        }
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        let runtime = std::path::PathBuf::from(runtime);
        for (kind, sub) in [("pipewire", "pipewire-0"), ("pulseaudio", "pulse/native")] {
            let socket = runtime.join(sub);
            if socket.exists() {
                out.push(AudioDeviceInfo { kind, name: "socket".into(), path: socket.to_string_lossy().into_owned() });
            }
        }
    }
    out
}

/// No audio backend in a GUI-less binary: the device list is empty and opening says why.
#[derive(Clone, Debug, Default)]
pub struct HeadlessAudio {
    open: bool,
}

impl AudioDevice for HeadlessAudio {
    fn describe(&self) -> String {
        let mut out = String::from("audio=no audio engine in the headless port (the real one is the JUCE/PipeWire device)\n");
        let devices = self.devices();
        if devices.is_empty() {
            out.push_str("alsa=none found\n");
        }
        for device in &devices {
            out.push_str(&device.line());
            out.push('\n');
        }
        out
    }

    fn open(&mut self) -> Result<(), String> {
        Err("no audio device in the headless port".into())
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

pub trait PluginHost {
    fn scan(&self) -> Result<Vec<String>, String>;
    fn instance(&self, id: &str) -> Result<String, String>;
}

/// No plugin hosting without the engine and the plugin formats.
#[derive(Clone, Debug, Default)]
pub struct HeadlessPlugins;

impl PluginHost for HeadlessPlugins {
    fn scan(&self) -> Result<Vec<String>, String> {
        Err("plugin scanning is not ported (no plugin formats or engine in the headless port)".into())
    }

    fn instance(&self, id: &str) -> Result<String, String> {
        Err(format!("cannot host plugin '{id}': plugin hosting is not ported"))
    }
}

pub trait RemoteControlHost {
    fn start(&self) -> crate::remote_control::State;
}

impl RemoteControlHost for crate::remote_control::Config {
    fn start(&self) -> crate::remote_control::State {
        crate::remote_control::start(self)
    }
}

pub trait CrashGuard {
    /// Installs the platform crash handlers writing into `folder` (created if needed).
    ///
    /// # Safety
    /// Changes process-wide signal/exception state; call once, on the main thread.
    unsafe fn install(&self, folder: &Path) -> Result<(), String>;
    /// The end-of-process text and the session value on one line.
    fn describe_signal(&self, sig: i32, session: &str) -> String;
    fn symbolize(&self, backtrace: &str, base: u64, symbol_of: impl FnMut(u64) -> String) -> String;
}

#[derive(Clone, Debug, Default)]
pub struct HeadlessCrashGuard;

impl CrashGuard for HeadlessCrashGuard {
    unsafe fn install(&self, folder: &Path) -> Result<(), String> {
        unsafe { lynx_platform::crash_handler::install(folder, 60) }
            .map_err(|e| format!("cannot install the crash handlers into {}: {e}", folder.display()))
    }

    fn describe_signal(&self, sig: i32, session: &str) -> String {
        format!("session={}\n{}\n", lynx_platform::crash_guard::one_line(session), lynx_platform::crash_guard::end_signal_step(sig))
    }

    fn symbolize(&self, backtrace: &str, base: u64, symbol_of: impl FnMut(u64) -> String) -> String {
        lynx_platform::crash_guard::symbolize_own_frames(backtrace, base, symbol_of)
    }
}

/// The parsed `--apply-update <setup> <folder> <pid> [project]` helper state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdatePlan {
    pub setup: String,
    pub folder: String,
    pub pid: u32,
    pub project: String,
}

impl UpdatePlan {
    pub fn parse(args: &[String]) -> Self {
        let get = |i: usize| args.get(i).cloned().unwrap_or_default();
        Self { setup: get(0), folder: get(1), pid: get(2).parse().unwrap_or(0), project: get(3) }
    }
}

pub trait UpdateInstaller {
    fn plan(&self, args: &[String]) -> UpdatePlan;
    fn install(&self, plan: &UpdatePlan) -> Result<(), String>;
}

#[derive(Clone, Debug, Default)]
pub struct HeadlessUpdater;

impl HeadlessUpdater {
    /// The `result.txt` the waiting app reads after the helper (`runApplyHelper`'s `finish`):
    /// `result=ok|failed` plus the detail, next to the setup file.
    fn write_result(plan: &UpdatePlan, ok: bool, detail: &str) {
        let setup = Path::new(&plan.setup);
        if let Some(parent) = setup.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::write(
                parent.join("result.txt"),
                format!("result={}\ndetail={detail}\n", if ok { "ok" } else { "failed" }),
            );
        }
    }
}

impl UpdateInstaller for HeadlessUpdater {
    fn plan(&self, args: &[String]) -> UpdatePlan {
        UpdatePlan::parse(args)
    }

    fn install(&self, plan: &UpdatePlan) -> Result<(), String> {
        // The C++ helper's checks before it touches the process; the install itself
        // (waiting for the pid, running the silent NSIS setup, relaunching) is Windows-only.
        let detail = if !Path::new(&plan.setup).is_file() {
            format!("missing {}", plan.setup)
        } else if !Path::new(&plan.folder).is_dir() {
            format!("missing {}", plan.folder)
        } else {
            format!(
                "applying '{}' into '{}' (pid {}) is Windows-only and not ported on this platform",
                plan.setup, plan.folder, plan.pid
            )
        };
        Self::write_result(plan, false, &detail);
        Err(detail)
    }
}

pub trait LiveSession {
    fn state(&self, options: &LiveOptions, project: Option<&Path>, default_name: &str) -> LiveSessionState;
    /// Whether this state may start: a host name, and the project it would open exists.
    fn validate(&self, state: &LiveSessionState) -> Result<(), String>;
    /// The session start as one line (name, relay, chat, follow, resume/auto-accept, project).
    fn plan_text(&self, state: &LiveSessionState) -> String;
    fn start(&self, state: &LiveSessionState) -> Result<(), String>;
}

#[derive(Clone, Debug, Default)]
pub struct HeadlessLive;

impl LiveSession for HeadlessLive {
    fn state(&self, options: &LiveOptions, project: Option<&Path>, default_name: &str) -> LiveSessionState {
        options.resolve(project, default_name)
    }

    fn validate(&self, state: &LiveSessionState) -> Result<(), String> {
        if state.name.trim().is_empty() {
            return Err("a live session needs a host name".into());
        }
        if let Some(project) = &state.project_file {
            if !project.is_file() {
                return Err(format!("the live session's project {} does not exist", project.display()));
            }
        }
        Ok(())
    }

    fn plan_text(&self, state: &LiveSessionState) -> String {
        format!(
            "live session '{}' relay={} chat={} follow={} resume={} autoAccept={} project={}",
            state.name,
            state.relay.as_deref().unwrap_or("-"),
            state.chat.as_deref().unwrap_or("-"),
            state.follow,
            state.resume,
            state.auto_accept,
            state.project_file.as_deref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into())
        )
    }

    fn start(&self, state: &LiveSessionState) -> Result<(), String> {
        self.validate(state)?;
        Err(format!(
            "starting {} is not ported (needs the GUI, the audio engine and the network)",
            self.plan_text(state)
        ))
    }
}

/// A `ControlHost` over an owned `Song`: the headless counterpart of the live engine for the
/// remote-control protocol. Edits commit as undo steps; playback/recording are flags (there is
/// no audio engine to play through), and extensions the host does not provide answer `None`.
pub struct SongHost {
    song: lynx_core::song::song::Song,
    epoch: String,
    name: String,
    path: String,
    stamp: u64,
    playing: bool,
    recording: bool,
    undo: Vec<lynx_core::song::song::Song>,
    redo: Vec<lynx_core::song::song::Song>,
}

impl SongHost {
    pub fn new(song: lynx_core::song::song::Song, name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            epoch: lynx_engine_j::remote_control::control_epoch(),
            song,
            name: name.into(),
            path: path.into(),
            stamp: 1,
            playing: false,
            recording: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn song(&self) -> &lynx_core::song::song::Song {
        &self.song
    }
}

impl lynx_engine_j::remote_control::ControlHost for SongHost {
    fn song(&self) -> &lynx_core::song::song::Song {
        &self.song
    }

    fn song_stamp(&self) -> u64 {
        self.stamp
    }

    fn control_epoch(&self) -> &str {
        &self.epoch
    }

    fn project_name(&self) -> String {
        self.name.clone()
    }

    fn project_path(&self) -> String {
        self.path.clone()
    }

    fn is_modified(&self) -> bool {
        !self.undo.is_empty()
    }

    fn is_recording(&self) -> bool {
        self.recording
    }

    fn playing(&self) -> bool {
        self.playing
    }

    fn position_ticks(&self) -> i64 {
        0
    }

    fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn edit_song(
        &mut self,
        change: &mut dyn FnMut(&mut lynx_core::song::song::Song) -> Result<(), lynx_engine_j::remote_error::RemoteError>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, lynx_engine_j::remote_error::RemoteError> {
        if cancelled() {
            return Err(lynx_engine_j::remote_error::RemoteError::invalid("cancelled"));
        }
        let mut next = self.song.clone();
        change(&mut next)?;
        self.undo.push(std::mem::replace(&mut self.song, next));
        self.redo.clear();
        self.stamp += 1;
        Ok(true)
    }

    fn start_playback(&mut self) {
        self.playing = true;
    }

    fn stop(&mut self) {
        self.playing = false;
        self.recording = false;
    }

    fn undo(&mut self, _cancelled: &dyn Fn() -> bool) -> Result<(), lynx_engine_j::remote_error::RemoteError> {
        match self.undo.pop() {
            Some(previous) => {
                self.redo.push(std::mem::replace(&mut self.song, previous));
                self.stamp += 1;
                Ok(())
            }
            None => Err(lynx_engine_j::remote_error::RemoteError::invalid("nothing to undo")),
        }
    }

    fn redo(&mut self, _cancelled: &dyn Fn() -> bool) -> Result<(), lynx_engine_j::remote_error::RemoteError> {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.song, next));
                self.stamp += 1;
                Ok(())
            }
            None => Err(lynx_engine_j::remote_error::RemoteError::invalid("nothing to redo")),
        }
    }
}

/// A fresh remote-control credential: 64 lower-case hex characters from `/dev/urandom`
/// (the discovery record's token, treated as a credential and never logged).
pub fn generate_token() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_ok();
    if !filled {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            ^ ((std::process::id() as u64) << 32);
        let mut x = seed;
        for slot in bytes.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *slot = x as u8;
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The loopback listener, reusing `lynx-engine-j`'s remote-control server: it binds a real
/// loopback socket and serves the `lynx-control/1` handshake and requests over a `SongHost`.
pub struct RemoteListener {
    listener: lynx_engine_j::remote_control::TcpListener,
    pub state: lynx_engine_j::remote_control::ServerState,
    pub port: u16,
    /// The credential this listener authenticates with (published only in the discovery record).
    pub token: String,
}

impl RemoteListener {
    pub fn bind() -> Result<Self, String> {
        Self::bind_with_token(generate_token())
    }

    pub fn bind_with_token(token: String) -> Result<Self, String> {
        let listener = lynx_engine_j::remote_control::TcpListener::bind_loopback()
            .map_err(|e| format!("cannot bind the remote-control loopback listener: {e}"))?;
        let port = listener.port().map_err(|e| format!("cannot read the remote-control port: {e}"))?;
        Ok(Self {
            listener,
            state: lynx_engine_j::remote_control::ServerState::new(lynx_engine_j::remote_control::control_epoch()),
            port,
            token,
        })
    }

    /// Accepts one connection (blocking).
    pub fn accept(&self) -> std::io::Result<lynx_engine_j::remote_control::TcpTransport> {
        self.listener.accept()
    }

    /// Serves one connection: the mutual-authentication handshake and one request.
    pub fn serve_one(
        &mut self,
        host: &mut SongHost,
    ) -> std::io::Result<()> {
        let transport = self.listener.accept()?;
        let mut connection = lynx_engine_j::remote_control::Connection::new(transport);
        connection.handle(&mut self.state, host, &self.token);
        Ok(())
    }

    /// Serves `connections` connections in order (blocking), returning how many were served.
    pub fn serve(&mut self, host: &mut SongHost, connections: usize) -> std::io::Result<usize> {
        let mut served = 0;
        while served < connections {
            self.serve_one(host)?;
            served += 1;
        }
        Ok(served)
    }

    /// Publishes the discovery record (`docs/REMOTE_CONTROL.md`): protocol, host, port, pid,
    /// app version and the token, owner-only on Unix. Written as `<path>.tmp` then renamed.
    pub fn publish_discovery(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let record = format!(
            "{{\"protocol\":\"lynx-control/1\",\"host\":\"127.0.0.1\",\"port\":{},\"pid\":{},\"appVersion\":\"{}\",\"token\":\"{}\"}}\n",
            self.port,
            std::process::id(),
            env!("CARGO_PKG_VERSION"),
            self.token
        );
        let tmp = path.with_extension("json.tmp");
        write_owner_only(&tmp, record.as_bytes())?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot publish {}: {e}", path.display()))
    }

    /// Removes the discovery record this listener published, if it is still the one at `path`.
    pub fn remove_discovery(&self, path: &Path) {
        if std::fs::read_to_string(path).is_ok_and(|text| text.contains(&self.token)) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        // tighten a pre-existing file that was created with looser permissions
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from(std::os::unix::fs::PermissionsExt::from_mode(0o600)));
        file.write_all(bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}

impl std::fmt::Debug for RemoteListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteListener").field("port", &self.port).field("epoch", &self.state.epoch).finish()
    }
}

/// The native project as the remote-control document codec (`ProjectDocument`).
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeProject;

impl lynx_engine_j::remote_document::ProjectDocument for NativeProject {
    fn to_json(&self, song: &lynx_core::song::song::Song) -> Result<String, String> {
        Ok(crate::project_file::to_json_exact(song))
    }

    fn from_json(&self, text: &str) -> Result<lynx_core::song::song::Song, String> {
        crate::project_file::from_json(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_and_plugins_report_their_boundary() {
        let mut audio = HeadlessAudio::default();
        assert!(audio.describe().contains("audio="));
        assert!(audio.open().is_err());
        assert!(!audio.is_open());
        audio.close();
        assert!(HeadlessPlugins.instance("x").unwrap_err().contains("not ported"));
        assert!(HeadlessPlugins.scan().is_err());
    }

    #[test]
    fn audio_enumeration_parsers() {
        let cards = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n 1 [USB            ]: USB-Audio - USB Audio\n----\n";
        assert_eq!(
            parse_alsa_cards(cards),
            vec![
                ("0".into(), "HDA Intel PCH".into()),
                ("1".into(), "USB Audio".into())
            ]
        );
        assert_eq!(classify_snd_node("pcmC0D0p"), Some("alsa-playback"));
        assert_eq!(classify_snd_node("pcmC1D0c"), Some("alsa-capture"));
        assert_eq!(classify_snd_node("midiC0D0"), Some("alsa-midi"));
        assert_eq!(classify_snd_node("controlC0"), Some("alsa-control"));
        assert_eq!(classify_snd_node("timer"), Some("alsa-timer"));
        assert_eq!(classify_snd_node("seq"), None);
        // The enumeration itself never opens a device and never panics without hardware.
        let _ = enumerate_audio_devices();
        assert!(generate_token().len() == 64);
        assert!(generate_token().chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn crash_guard_text_is_real() {
        let guard = HeadlessCrashGuard;
        let folder = std::env::temp_dir().join(format!("lynx-app-crash-{}", std::process::id()));
        assert!(unsafe { guard.install(&folder) }.is_ok());
        let _ = std::fs::remove_dir_all(&folder);
        let text = guard.describe_signal(7, "a\nb");
        assert!(text.contains("session=a b"), "{text}");
        assert!(text.contains("ended by signal 7"), "{text}");
        let out = guard.symbolize("LYNX.exe+0x10\n", 0x1000, |a| if a == 0x1010 { "foo()".into() } else { String::new() });
        assert!(out.contains("LYNX.exe+0x10  (foo())"), "{out}");
    }

    #[test]
    fn remote_listener_state_and_document_codec() {
        use lynx_engine_j::remote_document::{self, ProjectDocument};
        use lynx_core::song::song::Song;

        let listener = RemoteListener::bind().unwrap();
        assert!(listener.port > 0);
        assert!(!listener.state.epoch.is_empty());

        let song = Song::default();
        let doc = remote_document::bytes(&NativeProject, &song).unwrap();
        assert_eq!(remote_document::hash(&doc).len(), 64);
        let back = NativeProject.from_json(&doc).unwrap();
        assert_eq!(back.bpm, song.bpm);
    }

    #[test]
    fn remote_listener_serves_a_handshake_and_status() {
        use std::io::{BufRead, BufReader, Write};
        use lynx_core::song::song::Song;

        let token = "a".repeat(64);
        let mut listener = RemoteListener::bind_with_token(token.clone()).unwrap();
        let port = listener.port;
        let mut host = SongHost::new(Song::default(), "Headless", "");
        let server = std::thread::spawn(move || listener.serve(&mut host, 1));

        // A fake client over the real loopback socket: hello -> challenge -> auth -> ready -> status.
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let read_line = |reader: &mut BufReader<std::net::TcpStream>| {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            lynx_engine_j::json::Json::from_text(line.trim_end()).unwrap()
        };
        let client_nonce = "0123456789abcdef0123456789abcdef";
        writeln!(
            writer,
            "{}",
            lynx_engine_j::remote_control::object([
                ("type", lynx_engine_j::json::Json::String("hello".into())),
                ("protocol", lynx_engine_j::json::Json::String(lynx_engine_j::remote_control::PROTOCOL.into())),
                ("nonce", lynx_engine_j::json::Json::String(client_nonce.into())),
            ])
            .to_text()
        )
        .unwrap();
        let challenge = read_line(&mut reader);
        let server_nonce = challenge.get("nonce").and_then(lynx_engine_j::json::Json::as_str).unwrap();
        assert_eq!(
            challenge.get("proof").and_then(lynx_engine_j::json::Json::as_str),
            Some(lynx_engine_j::remote_auth::proof(&token, "server", client_nonce, server_nonce).as_str())
        );
        writeln!(
            writer,
            "{}",
            lynx_engine_j::remote_control::object([
                ("type", lynx_engine_j::json::Json::String("auth".into())),
                (
                    "proof",
                    lynx_engine_j::json::Json::String(lynx_engine_j::remote_auth::proof(&token, "client", client_nonce, server_nonce))
                ),
            ])
            .to_text()
        )
        .unwrap();
        assert_eq!(read_line(&mut reader).get("type").and_then(lynx_engine_j::json::Json::as_str), Some("ready"));
        writeln!(
            writer,
            "{}",
            lynx_engine_j::remote_control::object([
                ("op", lynx_engine_j::json::Json::String("status".into())),
                ("args", lynx_engine_j::json::Json::Object(Vec::new())),
            ])
            .to_text()
        )
        .unwrap();
        let response = read_line(&mut reader);
        assert_eq!(response.get("ok").and_then(lynx_engine_j::json::Json::as_bool), Some(true));
        assert_eq!(
            response.get("result").and_then(|r| r.get("project")).and_then(|p| p.get("name")).and_then(lynx_engine_j::json::Json::as_str),
            Some("Headless")
        );
        assert_eq!(server.join().unwrap().unwrap(), 1);

        // The discovery record carries the same port and token, owner-only.
        let listener = RemoteListener::bind_with_token(token.clone()).unwrap();
        let dir = std::env::temp_dir().join(format!("lynx-app-remote-{}", std::process::id()));
        let record = dir.join("control").join("connection.json");
        listener.publish_discovery(&record).unwrap();
        let text = std::fs::read_to_string(&record).unwrap();
        assert!(text.contains(&format!("\"port\":{}", listener.port)), "{text}");
        assert!(text.contains(&token), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&record).unwrap().permissions().mode() & 0o777, 0o600);
        }
        listener.remove_discovery(&record);
        assert!(!record.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_plan_and_live_state() {
        let updater = HeadlessUpdater;
        let plan = updater.plan(&["setup.exe".into(), "/opt/lynx".into(), "42".into(), "p.lynx".into()]);
        assert_eq!(plan.pid, 42);
        assert_eq!(plan.project, "p.lynx");
        assert!(updater.install(&plan).unwrap_err().contains("missing setup.exe"));

        // Existing setup + folder: the Windows-only install fails honestly and leaves result.txt.
        let dir = std::env::temp_dir().join(format!("lynx-app-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let setup = dir.join("setup.bin");
        std::fs::write(&setup, b"x").unwrap();
        let plan = updater.plan(&[setup.to_string_lossy().into_owned(), dir.to_string_lossy().into_owned(), "7".into()]);
        let err = updater.install(&plan).unwrap_err();
        assert!(err.contains("Windows-only"), "{err}");
        let result = std::fs::read_to_string(dir.join("result.txt")).unwrap();
        assert!(result.contains("result=failed"), "{result}");
        assert!(result.contains("detail="), "{result}");
        let _ = std::fs::remove_dir_all(&dir);

        let live = HeadlessLive;
        let options = LiveOptions { name: Some("Host".into()), resume: true, ..LiveOptions::default() };
        let state = live.state(&options, Some(Path::new("/p.lynx")), "Me");
        assert_eq!(state.name, "Host");
        assert!(state.resume && state.auto_accept);
        assert_eq!(state.project_file, None);
        assert!(live.validate(&state).is_ok());
        assert!(live.plan_text(&state).contains("live session 'Host'"));
        assert!(live.start(&state).unwrap_err().contains("not ported"));
        // A missing project file is refused before anything would start.
        let mut bad = state.clone();
        bad.project_file = Some(PathBuf::from("/definitely/not/here.lynx"));
        bad.resume = false;
        assert!(live.validate(&bad).unwrap_err().contains("does not exist"));
    }
}

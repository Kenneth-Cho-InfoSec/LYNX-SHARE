//! The local remote-control protocol: framing, the `lynx-control/1` mutual-authentication
//! handshake, request validation, dispatch over a `ControlHost`, change observation and the
//! per-connection state machine. Port of `src/engine/RemoteControl.cpp`.
//!
//! Boundary: the socket is a `Transport` (a real loopback `TcpTransport` is provided) and the
//! live AudioEngine is a `ControlHost`. The C++ runs dispatch on JUCE's message thread; here the
//! host is called synchronously and owns whatever thread discipline it needs.

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::project::PlayMode;
use lynx_core::song::session_ids;
use lynx_core::song::song::Song;

use crate::json::Json;
use crate::remote_auth;
use crate::remote_error::RemoteError;
use crate::remote_json;

pub const MAX_MESSAGE: usize = 1024 * 1024;
pub const MAX_HANDSHAKE: usize = 1024;
pub const PROTOCOL: &str = "lynx-control/1";

pub fn object(fields: impl IntoIterator<Item = (&'static str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

pub fn success(result: Json) -> Json {
    object([("ok", Json::Bool(true)), ("result", result)])
}

pub fn failure(error: &str, code: &str, uncertain: bool) -> Json {
    object([
        ("ok", Json::Bool(false)),
        ("error", Json::String(error.to_owned())),
        ("code", Json::String(code.to_owned())),
        ("uncertain", Json::Bool(uncertain)),
    ])
}

fn text(value: &str) -> Json {
    Json::String(value.to_owned())
}

/// The live engine as the control protocol sees it.
pub trait ControlHost {
    fn song(&self) -> &Song;
    fn song_stamp(&self) -> u64;
    fn control_epoch(&self) -> &str;
    fn project_name(&self) -> String;
    fn project_path(&self) -> String {
        String::new()
    }
    fn is_modified(&self) -> bool;
    fn is_recording(&self) -> bool;
    fn playing(&self) -> bool;
    fn position_ticks(&self) -> i64;
    fn can_undo(&self) -> bool;
    fn can_redo(&self) -> bool;
    fn history_error(&self) -> String {
        String::new()
    }
    fn device_state_hash(&self) -> String {
        String::new()
    }
    /// C++ `ModifierKeys::getCurrentModifiersRealtime().isAnyMouseButtonDown()`:
    /// a mutation must not land while the user is mid-gesture. The host app
    /// owns the message thread, so this is its boundary (default: no gesture).
    fn mouse_button_down(&self) -> bool {
        false
    }

    /// Edit a copy and commit it as one undo step. Returns whether anything changed.
    fn edit_song(
        &mut self,
        change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, RemoteError>;

    fn start_playback(&mut self);
    fn stop(&mut self);
    fn undo(&mut self, cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError>;
    fn redo(&mut self, cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError>;

    /// A copy of the project for a full remote snapshot (defaults to the live song).
    fn snapshot(&self) -> Song {
        self.song().clone()
    }

    /// Operations owned by the project/plugin/pattern/instrument/playlist adapters. `None` means
    /// this host does not provide that operation.
    fn dispatch_extension(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }

    fn dispatch_project(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }

    fn dispatch_plugin(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }

    fn dispatch_instrument(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }

    fn dispatch_pattern(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }

    fn dispatch_playlist(
        &mut self,
        _operation: &str,
        _args: &Json,
        _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        None
    }
}

/// A byte stream under the protocol. Reads may return `WouldBlock`/`TimedOut`; the framing code
/// retries until its deadline.
pub trait Transport {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize>;
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize>;
}

/// Loopback TCP, the C++ `juce::StreamingSocket`.
pub struct TcpTransport {
    stream: std::net::TcpStream,
}

impl TcpTransport {
    pub fn new(stream: std::net::TcpStream) -> std::io::Result<Self> {
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }
}

impl Transport for TcpTransport {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(out)
    }
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.stream.write(bytes)
    }
}

/// A loopback listener. `accept` blocks; callers run `Server::handle` per connection.
pub struct TcpListener {
    listener: std::net::TcpListener,
}

impl TcpListener {
    pub fn bind_loopback() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(false)?;
        Ok(Self { listener })
    }

    pub fn port(&self) -> std::io::Result<u16> {
        Ok(self.listener.local_addr()?.port())
    }

    pub fn accept(&self) -> std::io::Result<TcpTransport> {
        let (stream, _) = self.listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_millis(50)))?;
        stream.set_write_timeout(Some(Duration::from_millis(50)))?;
        TcpTransport::new(stream)
    }
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut data = vec![0u8; bytes];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut data)).is_ok();
    if !filled {
        use std::time::{SystemTime, UNIX_EPOCH};
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
            ^ ((std::process::id() as u64) << 32);
        let mut x = seed;
        for slot in data.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *slot = x as u8;
        }
    }
    let mut out = String::with_capacity(bytes * 2);
    for byte in data {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The public boot identity, independent of the private authentication token.
pub fn control_epoch() -> String {
    random_hex(16)
}

fn object_arg<'a>(args: &'a Json, field: &str) -> Option<&'a Json> {
    args.get(field)
}

fn number(args: &Json, field: &str, low: f64, high: f64) -> Result<f64, RemoteError> {
    let value = object_arg(args, field).ok_or_else(|| RemoteError::invalid(format!("{field} must be a number")))?;
    let n = value.as_f64().ok_or_else(|| RemoteError::invalid(format!("{field} must be a number")))?;
    if !n.is_finite() || n < low || n > high {
        return Err(RemoteError::invalid(format!("{field} is outside its allowed range")));
    }
    Ok(n)
}

fn integer(args: &Json, field: &str, low: i64, high: i64) -> Result<i64, RemoteError> {
    let n = number(args, field, low as f64, high as f64)?;
    if n.floor() != n {
        return Err(RemoteError::invalid(format!("{field} must be an integer")));
    }
    Ok(n as i64)
}

fn boolean(args: &Json, field: &str) -> Result<bool, RemoteError> {
    args.get(field)
        .and_then(Json::as_bool)
        .ok_or_else(|| RemoteError::invalid(format!("{field} must be true or false")))
}

fn index_for(args: &Json, size: usize) -> Result<i32, RemoteError> {
    if size == 0 {
        return Err(RemoteError::invalid("The requested collection is empty"));
    }
    Ok(integer(args, "index", 0, size as i64 - 1)? as i32)
}

fn instrument_text(kind: InstrumentKind, plugin: &str) -> String {
    match kind {
        InstrumentKind::Plugin => plugin.to_owned(),
        InstrumentKind::Sampler => "sampler".into(),
        InstrumentKind::AudioClip => "audioClip".into(),
        other => format!("native:{}", other as i32),
    }
}

#[derive(Clone, Debug)]
struct Change {
    revision: u64,
    kind: String,
}

/// Per-server state: boot epoch, observed revisions and the change ring.
#[derive(Clone, Debug, Default)]
pub struct ServerState {
    pub epoch: String,
    changes: Vec<Change>,
    observed_revision: u64,
    observed_project: String,
}

impl ServerState {
    pub fn new(epoch: impl Into<String>) -> Self {
        Self { epoch: epoch.into(), ..Default::default() }
    }

    fn observe<H: ControlHost>(&mut self, host: &H, kind: &str) {
        let revision = host.song_stamp();
        let project = host.song().project_id.clone();
        if self.observed_project != project {
            self.changes.clear();
            self.observed_revision = revision;
            self.observed_project = project;
        } else if revision != self.observed_revision {
            self.changes.push(Change { revision, kind: kind.to_owned() });
            while self.changes.len() > 128 {
                self.changes.remove(0);
            }
            self.observed_revision = revision;
        }
    }

    fn status<H: ControlHost>(&mut self, host: &H) -> Json {
        self.observe(host, "project");
        let song = host.song();
        object([
            ("project", object([
                ("id", text(&song.project_id)),
                ("name", text(&host.project_name())),
                ("path", text(&host.project_path())),
                ("modified", Json::Bool(host.is_modified())),
            ])),
            ("appVersion", text(env!("CARGO_PKG_VERSION"))),
            ("bpm", Json::Number(song.bpm)),
            ("beatsPerBar", Json::Number(song.beats_per_bar as f64)),
            ("beatUnit", Json::Number(song.beat_unit as f64)),
            ("barTicks", Json::Number(song.bar_ticks() as f64)),
            ("playing", Json::Bool(host.playing())),
            ("recording", Json::Bool(host.is_recording())),
            ("songMode", Json::Bool(song.mode == PlayMode::Song)),
            ("positionTicks", Json::Number(host.position_ticks() as f64)),
            ("ppq", Json::Number(lynx_core::song::meter::PPQ as f64)),
            ("currentPattern", Json::Number(song.current_pattern as f64)),
            ("channelCount", Json::Number(song.channels.size() as f64)),
            ("patternCount", Json::Number(song.patterns.len() as f64)),
            ("canUndo", Json::Bool(host.can_undo())),
            ("canRedo", Json::Bool(host.can_redo())),
            ("historyError", text(&host.history_error())),
            ("capabilities", capabilities()),
        ])
    }

    fn inspect<H: ControlHost>(&self, host: &H) -> Result<Json, RemoteError> {
        let song = host.song();
        if song.channels.size() + song.mixer.size() + song.patterns.len() + song.playlist.size() > 4096 {
            return Err(RemoteError::new("limit", "Session overview exceeds 4096 objects; use bounded project.read pages"));
        }
        let channels: Vec<Json> = song.channels.iter().enumerate().map(|(i, channel)| object([
            ("index", Json::Number(i as f64)),
            ("channelId", text(&session_ids::to_hex(channel.uid))),
            ("name", text(&channel.name)),
            ("instrument", text(&instrument_text(channel.instrument, &channel.plugin.name))),
            ("volume", Json::Number(channel.volume as f64)),
            ("pan", Json::Number(channel.pan as f64)),
            ("muted", Json::Bool(channel.muted)),
            ("mixer", Json::Number(channel.mixer_track as f64)),
        ])).collect();
        let mixer: Vec<Json> = song.mixer.iter().enumerate().map(|(i, track)| object([
            ("index", Json::Number(i as f64)),
            ("name", text(&track.name)),
            ("volume", Json::Number(track.volume as f64)),
            ("pan", Json::Number(track.pan as f64)),
            ("muted", Json::Bool(track.muted)),
            ("solo", Json::Bool(track.solo)),
        ])).collect();
        let patterns: Vec<Json> = song.patterns.iter().enumerate().map(|(i, pattern)| object([
            ("index", Json::Number(i as f64)),
            ("patternId", text(&session_ids::to_hex(pattern.uid))),
            ("name", text(&pattern.name)),
            ("lengthTicks", Json::Number(pattern.set_length() as f64)),
            ("effectiveLengthTicks", Json::Number(pattern.effective_length(song.meter()) as f64)),
            ("colour", Json::Number(pattern.colour as f64)),
            ("noteCount", Json::Number(pattern.notes.size() as f64)),
        ])).collect();
        let playlist: Vec<Json> = song.playlist.iter().enumerate().map(|(i, clip)| object([
            ("index", Json::Number(i as f64)),
            ("clipId", text(&session_ids::to_hex(clip.uid))),
            ("kind", Json::Number(match clip.kind {
                lynx_core::song::clip::ClipKind::Pattern => 0.0,
                lynx_core::song::clip::ClipKind::Audio => 1.0,
                lynx_core::song::clip::ClipKind::Automation => 2.0,
            })),
            ("pattern", Json::Number(clip.pattern as f64)),
            ("track", Json::Number(clip.track as f64)),
            ("channel", Json::Number(clip.channel as f64)),
            ("automation", Json::Number(clip.automation as f64)),
            ("start", Json::Number(clip.start as f64)),
            ("length", Json::Number(clip.length as f64)),
            ("offset", Json::Number(clip.offset as f64)),
            ("muted", Json::Bool(clip.muted)),
        ])).collect();
        Ok(object([
            ("project", object([
                ("name", text(&host.project_name())),
                ("id", text(&song.project_id)),
                ("path", text(&host.project_path())),
                ("modified", Json::Bool(host.is_modified())),
            ])),
            ("controlEpoch", text(host.control_epoch())),
            ("appVersion", text(env!("CARGO_PKG_VERSION"))),
            ("bpm", Json::Number(song.bpm)),
            ("beatsPerBar", Json::Number(song.beats_per_bar as f64)),
            ("beatUnit", Json::Number(song.beat_unit as f64)),
            ("barTicks", Json::Number(song.bar_ticks() as f64)),
            ("playing", Json::Bool(host.playing())),
            ("recording", Json::Bool(host.is_recording())),
            ("songMode", Json::Bool(song.mode == PlayMode::Song)),
            ("positionTicks", Json::Number(host.position_ticks() as f64)),
            ("ppq", Json::Number(lynx_core::song::meter::PPQ as f64)),
            ("channels", Json::Array(channels)),
            ("mixer", Json::Array(mixer)),
            ("patterns", Json::Array(patterns)),
            ("currentPattern", Json::Number(song.current_pattern as f64)),
            ("playlist", Json::Array(playlist)),
            ("capabilities", capabilities()),
            ("canUndo", Json::Bool(host.can_undo())),
            ("canRedo", Json::Bool(host.can_redo())),
            ("revision", Json::Number(host.song_stamp() as f64)),
        ]))
    }

    fn dispatch<H: ControlHost>(
        &mut self,
        host: &mut H,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Json, RemoteError> {
        self.observe(host, "project");
        if operation == "status" {
            return Ok(self.status(host));
        }
        if operation == "device.state" {
            return Ok(object([("deviceStateHash", text(&host.device_state_hash()))]));
        }
        if operation == "changes" {
            let from = integer(args, "fromRevision", 0, 9_007_199_254_740_991)? as u64;
            let limit = if args.get("limit").is_some() { integer(args, "limit", 1, 128)? as usize } else { 128 };
            let entries: Vec<Json> = self
                .changes
                .iter()
                .filter(|change| change.revision > from)
                .take(limit)
                .map(|change| object([("revision", Json::Number(change.revision as f64)), ("kind", text(&change.kind))]))
                .collect();
            let last = entries.last().and_then(|e| e.get("revision")).and_then(Json::as_f64).unwrap_or(0.0) as u64;
            let has_more = !self.changes.is_empty() && !entries.is_empty() && last < self.changes.last().map(|c| c.revision).unwrap_or(0);
            return Ok(object([
                ("changes", Json::Array(entries)),
                ("fromRevision", Json::Number(from as f64)),
                ("gap", Json::Bool(from != host.song_stamp() && (self.changes.is_empty() || from < self.changes[0].revision.saturating_sub(1)))),
                ("hasMore", Json::Bool(has_more)),
            ]));
        }
        if operation == "api.describe" {
            let operations = [
                "api.describe", "status", "changes", "session.inspect", "device.state", "project.read", "project.edit",
                "pattern.create", "pattern.clone", "pattern.set", "pattern.notes", "plugin.inspect", "effect.catalog",
                "instrument.catalog", "playlist.inspect", "tempo.set", "mixer.set", "channel.set", "channel.create",
                "instrument.replace", "pattern.replace_notes", "plugin.parameters_set", "effect.load", "effect.remove",
                "playlist.edit", "transport.play", "transport.stop", "history.undo", "history.redo",
            ];
            return Ok(object([
                ("protocol", text(PROTOCOL)),
                ("apiVersion", Json::Number(1.0)),
                ("projectFormat", text("lynx-json/1")),
                ("maxRequestBytes", Json::Number(MAX_MESSAGE as f64)),
                ("maxResponseBytes", Json::Number(MAX_MESSAGE as f64)),
                ("authentication", text("hmac-sha256-mutual")),
                ("capabilities", capabilities()),
                ("operations", Json::Array(operations.iter().map(|op| text(op)).collect())),
            ]));
        }
        if operation == "session.inspect" {
            return self.inspect(host);
        }
        if operation == "pattern.notes" {
            let song = host.song();
            let index = index_for(args, song.patterns.len())?;
            let source = &song.patterns[index as usize].notes;
            let total = source.size() as i64;
            let offset = if args.get("offset").is_some() { integer(args, "offset", 0, 1_000_000_000)? } else { 0 };
            let limit = if args.get("limit").is_some() { integer(args, "limit", 1, 256)? } else { 256 };
            let mut notes = Vec::new();
            let mut i = offset;
            while i < total && i - offset < limit {
                notes.push(crate::remote_notes::to_value(&source[i as usize]));
                i += 1;
            }
            let mut result = object([
                ("index", Json::Number(index as f64)),
                ("notes", Json::Array(notes)),
                ("offset", Json::Number(offset as f64)),
                ("totalNotes", Json::Number(total as f64)),
                ("revision", Json::Number(host.song_stamp() as f64)),
            ]);
            if offset < total && total - offset > limit {
                result.set("nextOffset", Json::Number((offset + limit) as f64));
            }
            return Ok(result);
        }
        if operation == "project.read" {
            if let Some(result) = host.dispatch_project(operation, args, cancelled) {
                return result;
            }
        }
        if operation == "plugin.inspect" || operation == "effect.catalog" {
            if let Some(result) = host.dispatch_plugin(operation, args, cancelled) {
                return result;
            }
        }
        if operation == "instrument.catalog" {
            if let Some(result) = host.dispatch_instrument(operation, args, cancelled) {
                return result;
            }
        }
        if operation == "playlist.inspect" {
            if let Some(result) = host.dispatch_playlist(operation, args, cancelled) {
                return result;
            }
        }
        if operation == "transport.stop" {
            host.stop();
            return Ok(object([("playing", Json::Bool(false))]));
        }
        if let Some(result) = host.dispatch_extension(operation, args, cancelled) {
            return result;
        }
        let known = matches!(
            operation,
            "transport.play" | "tempo.set" | "mixer.set" | "channel.set" | "pattern.replace_notes"
                | "history.undo" | "history.redo" | "project.read" | "project.edit"
                | "pattern.create" | "pattern.clone" | "pattern.set"
                | "playlist.edit" | "channel.create" | "instrument.replace"
                | "plugin.parameters_set" | "effect.load" | "effect.remove"
        );
        if !known {
            return Err(RemoteError::invalid(format!("Unsupported operation: {operation}")));
        }
        // Every mutation is bound to the project, revision and epoch the client observed.
        let song = host.song();
        if args.get("expectedProjectId").and_then(Json::as_str) != Some(song.project_id.as_str()) || song.project_id.is_empty() {
            return Err(RemoteError::new("changed", "Project changed or expectedProjectId is missing; inspect the session again"));
        }
        if args.get("expectedEpoch").and_then(Json::as_str) != Some(host.control_epoch()) {
            return Err(RemoteError::new("changed", "LYNX control restarted or expectedEpoch is missing; inspect the session again"));
        }
        let revision = args.get("expectedRevision").and_then(Json::as_f64).ok_or_else(|| {
            RemoteError::new("changed", "Project changed since it was read or expectedRevision is missing; inspect the session again")
        })?;
        if revision < 0.0 || revision.fract() != 0.0 || revision as u64 != host.song_stamp() {
            return Err(RemoteError::new("changed", "Project changed since it was read or expectedRevision is missing; inspect the session again"));
        }
        if host.is_recording() {
            return Err(RemoteError::new("busy", "Stop recording before changing the project through remote control"));
        }
        if host.mouse_button_down() {
            return Err(RemoteError::new("busy", "Finish the current mouse gesture before remote editing or history changes"));
        }
        // C++: `hasProperty("expectedDeviceStateHash")` on undo/redo requires a
        // string equal to the current hash; a non-string fence refuses too.
        if args.get("expectedDeviceStateHash").is_some()
            && (operation == "history.undo" || operation == "history.redo")
            && args.get("expectedDeviceStateHash").and_then(Json::as_str) != Some(host.device_state_hash().as_str())
        {
            return Err(RemoteError::new("changed", "A device changed since the observed history fence; undo was refused"));
        }
        if let Some(result) = host.dispatch_project(operation, args, cancelled) {
            return result;
        }
        if let Some(result) = host.dispatch_plugin(operation, args, cancelled) {
            return result;
        }
        if let Some(result) = host.dispatch_instrument(operation, args, cancelled) {
            return result;
        }
        if let Some(result) = host.dispatch_pattern(operation, args, cancelled) {
            return result;
        }
        if let Some(result) = host.dispatch_playlist(operation, args, cancelled) {
            return result;
        }
        if operation == "transport.play" {
            host.start_playback();
            return Ok(object([("playing", Json::Bool(host.playing()))]));
        }
        if operation == "tempo.set" {
            let bpm = number(args, "bpm", lynx_core::song::automation::MIN_TEMPO, lynx_core::song::automation::MAX_TEMPO)?;
            if bpm != host.song().bpm {
                host.edit_song(&mut |song| {
                    song.bpm = bpm;
                    Ok(())
                }, cancelled)?;
            }
            return Ok(object([("bpm", Json::Number(host.song().bpm))]));
        }
        if operation == "mixer.set" || operation == "channel.set" {
            let is_mixer = operation == "mixer.set";
            let index = index_for(args, if is_mixer { host.song().mixer.size() } else { host.song().channels.size() })?;
            let volume = args.get("volume").is_some();
            let pan = args.get("pan").is_some();
            let muted = args.get("muted").is_some();
            let solo = args.get("solo").is_some();
            if !volume && !pan && !muted && !solo {
                return Err(RemoteError::invalid("Supply at least one control to change"));
            }
            if solo && !is_mixer {
                return Err(RemoteError::invalid("channel.set does not support solo"));
            }
            let v = if volume { number(args, "volume", 0.0, 1.0)? as f32 } else { 0.0 };
            let p = if pan { number(args, "pan", -1.0, 1.0)? as f32 } else { 0.0 };
            let m = if muted { boolean(args, "muted")? } else { false };
            let so = if solo { boolean(args, "solo")? } else { false };
            host.edit_song(&mut |song| {
                if is_mixer {
                    let track = &mut song.mixer.edit()[index as usize];
                    if volume { track.volume = v; }
                    if pan { track.pan = p; }
                    if muted { track.muted = m; }
                    if solo { track.solo = so; }
                } else {
                    let channel = &mut song.channels.edit()[index as usize];
                    if volume { channel.volume = v; }
                    if pan { channel.pan = p; }
                    if muted { channel.muted = m; }
                }
                Ok(())
            }, cancelled)?;
            return Ok(object([("index", Json::Number(index as f64)), ("changed", Json::Bool(true))]));
        }
        if operation == "pattern.replace_notes" {
            if host.playing() {
                return Err(RemoteError::invalid("Stop playback before replacing pattern notes"));
            }
            let index = index_for(args, host.song().patterns.len())?;
            let Some(input) = args.get("notes").and_then(Json::as_array) else {
                return Err(RemoteError::invalid("notes must be an array of at most 10000 notes"));
            };
            if input.len() > 10_000 {
                return Err(RemoteError::invalid("notes must be an array of at most 10000 notes"));
            }
            let channel_count = host.song().channels.size();
            let mut notes = Vec::with_capacity(input.len());
            for value in input {
                notes.push(crate::remote_notes::from_value(value, channel_count).map_err(RemoteError::invalid)?);
            }
            let count = notes.len();
            host.edit_song(&mut |song| {
                let pattern = &mut song.patterns[index as usize];
                pattern.notes = lynx_core::cowvector::CowVector::from_vec(notes.clone());
                pattern.sort_notes();
                Ok(())
            }, cancelled)?;
            return Ok(object([("index", Json::Number(index as f64)), ("noteCount", Json::Number(count as f64))]));
        }
        if operation == "history.undo" || operation == "history.redo" {
            if host.playing() {
                return Err(RemoteError::invalid("Stop playback before changing history"));
            }
            let undo = operation == "history.undo";
            let available = if undo { host.can_undo() } else { host.can_redo() };
            if available {
                if undo { host.undo(cancelled)?; } else { host.redo(cancelled)?; }
            }
            return Ok(object([
                ("changed", Json::Bool(available)),
                ("canUndo", Json::Bool(host.can_undo())),
                ("canRedo", Json::Bool(host.can_redo())),
            ]));
        }
        Err(RemoteError::invalid(format!("Unsupported operation: {operation}")))
    }
}

fn capabilities() -> Json {
    object([
        ("pluginParameters", Json::Bool(true)),
        ("effects", Json::Bool(true)),
        ("playlist", Json::Bool(true)),
        ("instruments", Json::Bool(true)),
        ("patterns", Json::Bool(true)),
        ("projectDocument", Json::Bool(true)),
        ("projectTransactions", Json::Bool(true)),
        ("deviceStateHash", Json::Bool(true)),
        ("changePolling", Json::Bool(true)),
    ])
}

/// Validate a request line and run it against the host.
pub fn request<H: ControlHost>(state: &mut ServerState, host: &mut H, bytes: &[u8]) -> Json {
    if !remote_json::within_nesting_limit(bytes, 64) {
        return failure("Request is invalid UTF-8 or exceeds the JSON nesting limit", "invalid", false);
    }
    let input_text = String::from_utf8_lossy(bytes);
    let input = match Json::from_text(&input_text) {
        Ok(value) => value,
        Err(_) => return failure("Invalid JSON request", "invalid", false),
    };
    let Some(fields) = input.as_object() else {
        return failure("Invalid JSON request", "invalid", false);
    };
    if fields.len() != 2 || input.has("token") {
        return failure("Authenticated requests require only op and args", "invalid", false);
    }
    let op = input.get("op").and_then(Json::as_str).unwrap_or("");
    if op.is_empty() || op.len() > 100 || input.get("args").and_then(Json::as_object).is_none() {
        return failure("Request needs an operation string and an args object", "invalid", false);
    }
    let args = input.get("args").unwrap();
    let cancelled = || false;
    match state.dispatch(host, op, args, &cancelled) {
        Ok(mut result) => {
            state.observe(host, op);
            if op != "project.read" || !result.has("revision") {
                result.set("revision", Json::Number(host.song_stamp() as f64));
            }
            if op != "project.read" || !result.has("projectId") {
                result.set("projectId", text(&host.song().project_id));
            }
            result.set("controlEpoch", text(host.control_epoch()));
            success(result)
        }
        Err(error) => failure(&error.message, &error.code, error.uncertain),
    }
}

/// One authenticated connection's framing state.
pub struct Connection<T: Transport> {
    transport: T,
    pending: Vec<u8>,
}

impl<T: Transport> Connection<T> {
    pub fn new(transport: T) -> Self {
        Self { transport, pending: Vec::new() }
    }

    fn clock() -> Instant {
        Instant::now()
    }

    fn read_line(&mut self, limit: usize, deadline: Instant) -> Result<Vec<u8>, ()> {
        loop {
            if let Some(newline) = self.pending.iter().position(|&b| b == b'\n') {
                if newline > limit {
                    return Err(());
                }
                let line = self.pending[..newline].to_vec();
                self.pending.drain(..=newline);
                return Ok(line);
            }
            if self.pending.len() > limit {
                return Err(());
            }
            if Instant::now() >= deadline {
                return Err(());
            }
            let mut chunk = [0u8; 4096];
            let room = (limit + 1).saturating_sub(self.pending.len()).min(chunk.len());
            match self.transport.read(&mut chunk[..room]) {
                Ok(0) => return Err(()),
                Ok(count) => self.pending.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock || error.kind() == std::io::ErrorKind::TimedOut => continue,
                Err(_) => return Err(()),
            }
        }
    }

    fn write_frame(&mut self, value: &Json, limit: usize, deadline: Instant) -> Result<(), ()> {
        let mut output = value.to_text().into_bytes();
        if output.len() > limit {
            return Err(());
        }
        output.push(b'\n');
        let mut sent = 0;
        while sent < output.len() {
            if Instant::now() >= deadline {
                return Err(());
            }
            match self.transport.write(&output[sent..]) {
                Ok(0) => return Err(()),
                Ok(count) => sent += count,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock || error.kind() == std::io::ErrorKind::TimedOut => continue,
                Err(_) => return Err(()),
            }
        }
        Ok(())
    }

    fn authenticate(&mut self, token: &str) -> Result<(), ()> {
        let deadline = Self::clock() + Duration::from_secs(2);
        let line = self.read_line(MAX_HANDSHAKE, deadline)?;
        if !remote_json::within_nesting_limit(&line, 8) {
            return Err(());
        }
        let hello = Json::from_text(&String::from_utf8_lossy(&line)).map_err(|_| ())?;
        let fields = hello.as_object().ok_or(())?;
        if fields.len() != 3
            || hello.get("type").and_then(Json::as_str) != Some("hello")
            || hello.get("protocol").and_then(Json::as_str) != Some(PROTOCOL)
            || !hello.get("nonce").and_then(Json::as_str).is_some_and(|nonce| remote_auth::is_lower_hex(nonce, 32))
        {
            return Err(());
        }
        let client_nonce = hello.get("nonce").unwrap().as_str().unwrap().to_owned();
        let server_nonce = random_hex(16);
        let challenge = object([
            ("type", text("challenge")),
            ("protocol", text(PROTOCOL)),
            ("nonce", text(&server_nonce)),
            ("proof", text(&remote_auth::proof(token, "server", &client_nonce, &server_nonce))),
        ]);
        self.write_frame(&challenge, MAX_HANDSHAKE, deadline)?;
        let line = self.read_line(MAX_HANDSHAKE, deadline)?;
        if !remote_json::within_nesting_limit(&line, 8) {
            return Err(());
        }
        let auth = Json::from_text(&String::from_utf8_lossy(&line)).map_err(|_| ())?;
        let fields = auth.as_object().ok_or(())?;
        if fields.len() != 2 || auth.get("type").and_then(Json::as_str) != Some("auth") {
            return Err(());
        }
        let supplied = auth.get("proof").and_then(Json::as_str).ok_or(())?;
        let expected = remote_auth::proof(token, "client", &client_nonce, &server_nonce);
        if !remote_auth::is_lower_hex(supplied, 64) || !remote_auth::constant_time_equal(supplied, &expected) {
            return Err(());
        }
        self.write_frame(
            &object([("type", text("ready")), ("protocol", text(PROTOCOL))]),
            MAX_HANDSHAKE,
            deadline,
        )
    }

    /// Authenticate, read one request, dispatch and write one response.
    pub fn handle<H: ControlHost>(&mut self, state: &mut ServerState, host: &mut H, token: &str) {
        if self.authenticate(token).is_err() {
            let _ = self.write_frame(
                &failure("Authentication failed; lynx-control/1 mutual authentication is required", "invalid", false),
                MAX_HANDSHAKE,
                Self::clock() + Duration::from_millis(500),
            );
            return;
        }
        let line = match self.read_line(MAX_MESSAGE, Self::clock() + Duration::from_secs(2)) {
            Ok(line) => line,
            Err(()) => {
                let _ = self.write_frame(
                    &failure("Authenticated request exceeded its byte or time limit", "invalid", false),
                    MAX_MESSAGE,
                    Self::clock() + Duration::from_secs(2),
                );
                return;
            }
        };
        let mut response = request(state, host, &line);
        if response.to_text().len() > MAX_MESSAGE {
            response = failure("Response exceeds 1 MiB; request a smaller collection", "invalid", false);
        }
        let _ = self.write_frame(&response, MAX_MESSAGE, Self::clock() + Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpStream;

    struct FakeHost {
        song: Song,
        stamp: u64,
        epoch: String,
        playing: bool,
        mouse: bool,
    }

    impl ControlHost for FakeHost {
        fn song(&self) -> &Song { &self.song }
        fn song_stamp(&self) -> u64 { self.stamp }
        fn control_epoch(&self) -> &str { &self.epoch }
        fn project_name(&self) -> String { "Test".into() }
        fn is_modified(&self) -> bool { false }
        fn is_recording(&self) -> bool { false }
        fn playing(&self) -> bool { self.playing }
        fn position_ticks(&self) -> i64 { 0 }
        fn can_undo(&self) -> bool { false }
        fn can_redo(&self) -> bool { false }
        fn device_state_hash(&self) -> String { "d".repeat(64) }
        fn mouse_button_down(&self) -> bool { self.mouse }
        fn edit_song(&mut self, change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>, cancelled: &dyn Fn() -> bool) -> Result<bool, RemoteError> {
            if cancelled() { return Err(RemoteError::invalid("cancelled")); }
            let mut next = self.song.clone();
            change(&mut next)?;
            self.song = next;
            self.stamp += 1;
            Ok(true)
        }
        fn start_playback(&mut self) { self.playing = true; }
        fn stop(&mut self) { self.playing = false; }
        fn undo(&mut self, _: &dyn Fn() -> bool) -> Result<(), RemoteError> { Ok(()) }
        fn redo(&mut self, _: &dyn Fn() -> bool) -> Result<(), RemoteError> { Ok(()) }
    }

    fn host() -> FakeHost {
        let mut song = Song::default();
        song.project_id = "p1".into();
        song.patterns.resize(1, Default::default());
        FakeHost { song, stamp: 7, epoch: "e1".into(), playing: false, mouse: false }
    }

    fn object(fields: impl IntoIterator<Item = (&'static str, Json)>) -> Json {
        super::object(fields)
    }

    // RemoteControl.cpp's `changes`: hasMore only when a page returned entries that are not the
    // last change.
    #[test]
    fn changes_has_more_only_with_entries() {
        let mut host = host();
        let mut state = ServerState::new("epoch");
        host.stamp = 10;
        state.observe(&host, "project");
        host.stamp = 11;
        state.observe(&host, "project");
        host.stamp = 12;
        state.observe(&host, "project");

        let empty = request(&mut state, &mut host, br#"{"op":"changes","args":{"fromRevision":12}}"#);
        assert_eq!(empty.get("result").unwrap().get("hasMore").and_then(Json::as_bool), Some(false));

        let page = request(&mut state, &mut host, br#"{"op":"changes","args":{"fromRevision":10,"limit":1}}"#);
        let result = page.get("result").unwrap();
        assert_eq!(result.get("changes").and_then(Json::as_array).map(|a| a.len()), Some(1));
        assert_eq!(result.get("hasMore").and_then(Json::as_bool), Some(true));
    }

    // RemoteControl.cpp: status and api.describe expose the same capabilities, changes
    // validates its page, and device.state is the host hash.
    #[test]
    fn status_describe_changes_and_device_state() {
        let mut host = host();
        let mut state = ServerState::new("e1");
        let status = request(&mut state, &mut host, br#"{"op":"status","args":{}}"#);
        let status = status.get("result").unwrap();
        assert_eq!(status.get("project").unwrap().get("id").and_then(Json::as_str), Some("p1"));
        assert_eq!(status.get("bpm").and_then(Json::as_f64), Some(130.0));
        assert_eq!(status.get("patternCount").and_then(Json::as_f64), Some(1.0));
        assert_eq!(status.get("channelCount").and_then(Json::as_f64), Some(0.0));
        let capabilities = status.get("capabilities").unwrap();
        for key in [
            "pluginParameters", "effects", "playlist", "instruments", "patterns", "projectDocument",
            "projectTransactions", "deviceStateHash", "changePolling",
        ] {
            assert_eq!(capabilities.get(key).and_then(Json::as_bool), Some(true), "{key}");
        }

        let describe = request(&mut state, &mut host, br#"{"op":"api.describe","args":{}}"#);
        let describe = describe.get("result").unwrap();
        assert_eq!(describe.get("protocol").and_then(Json::as_str), Some("lynx-control/1"));
        assert_eq!(describe.get("maxRequestBytes").and_then(Json::as_f64), Some(1_048_576.0));
        assert_eq!(describe.get("authentication").and_then(Json::as_str), Some("hmac-sha256-mutual"));
        let operations = describe.get("operations").and_then(Json::as_array).unwrap();
        for op in ["status", "changes", "session.inspect", "device.state", "project.read", "project.edit", "history.undo", "history.redo"] {
            assert!(operations.iter().any(|o| o.as_str() == Some(op)), "{op}");
        }

        let gap = request(&mut state, &mut host, br#"{"op":"changes","args":{"fromRevision":0}}"#);
        assert_eq!(gap.get("result").unwrap().get("gap").and_then(Json::as_bool), Some(true));
        for bad in [r#"{"limit":0}"#, r#"{"limit":129}"#, r#"{"limit":1.5}"#, r#"{"future":1}"#] {
            let response = request(&mut state, &mut host, format!(r#"{{"op":"changes","args":{bad}}}"#).as_bytes());
            assert_eq!(response.get("code").and_then(Json::as_str), Some("invalid"), "{bad}");
        }
        let device = request(&mut state, &mut host, br#"{"op":"device.state","args":{}}"#);
        let hash = device.get("result").unwrap().get("deviceStateHash").and_then(Json::as_str).unwrap();
        assert_eq!(hash.len(), 64);
    }

    fn read_line(reader: &mut BufReader<TcpStream>) -> Json {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        Json::from_text(line.trim_end()).unwrap()
    }

    // A fake client over a real loopback socket: hello -> challenge -> auth -> ready ->
    // request -> response, including a rejected proof.
    #[test]
    fn fake_client_handshake_and_dispatch() {
        let token = "a".repeat(64);
        let listener = TcpListener::bind_loopback().unwrap();
        let port = listener.port().unwrap();
        let server_token = token.clone();
        let server = std::thread::spawn(move || {
            let transport = listener.accept().unwrap();
            let mut host = host();
            let mut state = ServerState::new("epoch");
            let mut connection = Connection::new(transport);
            connection.handle(&mut state, &mut host, &server_token);
        });

        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let client_nonce = "0123456789abcdef0123456789abcdef";
        writer.write_all(object([
            ("type", Json::String("hello".into())),
            ("protocol", Json::String(PROTOCOL.into())),
            ("nonce", Json::String(client_nonce.into())),
        ]).to_text().as_bytes()).unwrap();
        writer.write_all(b"\n").unwrap();

        let challenge = read_line(&mut reader);
        assert_eq!(challenge.get("type").and_then(Json::as_str), Some("challenge"));
        let server_nonce = challenge.get("nonce").and_then(Json::as_str).unwrap();
        assert_eq!(
            challenge.get("proof").and_then(Json::as_str),
            Some(remote_auth::proof(&token, "server", client_nonce, server_nonce).as_str())
        );
        writer.write_all(object([
            ("type", Json::String("auth".into())),
            ("proof", Json::String(remote_auth::proof(&token, "client", client_nonce, server_nonce))),
        ]).to_text().as_bytes()).unwrap();
        writer.write_all(b"\n").unwrap();
        let ready = read_line(&mut reader);
        assert_eq!(ready.get("type").and_then(Json::as_str), Some("ready"));

        let request = object([
            ("op", Json::String("status".into())),
            ("args", Json::Object(Vec::new())),
        ]);
        writer.write_all(request.to_text().as_bytes()).unwrap();
        writer.write_all(b"\n").unwrap();
        let response = read_line(&mut reader);
        assert_eq!(response.get("ok").and_then(Json::as_bool), Some(true));
        let result = response.get("result").unwrap();
        assert_eq!(result.get("project").unwrap().get("id").and_then(Json::as_str), Some("p1"));
        assert_eq!(result.get("revision").and_then(Json::as_f64), Some(7.0));
        assert_eq!(result.get("controlEpoch").and_then(Json::as_str), Some("e1"));
        server.join().unwrap();
    }

    fn client_request(port: u16, token: &str, operation: &str, args: Json) -> Json {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let client_nonce = "0123456789abcdef0123456789abcdef";
        writer
            .write_all(
                object([
                    ("type", Json::String("hello".into())),
                    ("protocol", Json::String(PROTOCOL.into())),
                    ("nonce", Json::String(client_nonce.into())),
                ])
                .to_text()
                .as_bytes(),
            )
            .unwrap();
        writer.write_all(b"\n").unwrap();
        let challenge = read_line(&mut reader);
        let server_nonce = challenge.get("nonce").and_then(Json::as_str).unwrap();
        assert_eq!(
            challenge.get("proof").and_then(Json::as_str),
            Some(remote_auth::proof(token, "server", client_nonce, server_nonce).as_str())
        );
        writer
            .write_all(
                object([
                    ("type", Json::String("auth".into())),
                    ("proof", Json::String(remote_auth::proof(token, "client", client_nonce, server_nonce))),
                ])
                .to_text()
                .as_bytes(),
            )
            .unwrap();
        writer.write_all(b"\n").unwrap();
        assert_eq!(read_line(&mut reader).get("type").and_then(Json::as_str), Some("ready"));
        writer
            .write_all(object([("op", Json::String(operation.into())), ("args", args)]).to_text().as_bytes())
            .unwrap();
        writer.write_all(b"\n").unwrap();
        read_line(&mut reader)
    }

    // End to end over the real loopback transport: a guarded mutation on a second connection.
    #[test]
    fn loopback_guarded_mutation() {
        let token = "a".repeat(64);
        let listener = TcpListener::bind_loopback().unwrap();
        let port = listener.port().unwrap();
        let server_token = token.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut host = host();
            let mut state = ServerState::new("e1");
            for _ in 0..2 {
                let transport = listener.accept().unwrap();
                let mut connection = Connection::new(transport);
                connection.handle(&mut state, &mut host, &server_token);
            }
            tx.send(host.song.bpm).unwrap();
        });
        let status = client_request(port, &token, "status", Json::Object(Vec::new()));
        assert_eq!(status.get("ok").and_then(Json::as_bool), Some(true));
        let guarded = Json::from_text(
            r#"{"bpm":140,"expectedProjectId":"p1","expectedEpoch":"e1","expectedRevision":7}"#,
        )
        .unwrap();
        let changed = client_request(port, &token, "tempo.set", guarded);
        assert_eq!(changed.get("ok").and_then(Json::as_bool), Some(true));
        server.join().unwrap();
        assert_eq!(rx.recv().unwrap(), 140.0);
    }

    #[test]
    fn request_validation_and_mutations() {
        let mut host = host();
        let mut state = ServerState::new("e1");
        let bad = request(&mut state, &mut host, b"{not json");
        assert_eq!(bad.get("ok").and_then(Json::as_bool), Some(false));

        let missing_guard = request(&mut state, &mut host, br#"{"op":"tempo.set","args":{"bpm":140}}"#);
        assert_eq!(missing_guard.get("code").and_then(Json::as_str), Some("changed"));

        let guarded = Json::from_text(r#"{"op":"tempo.set","args":{"bpm":140,"expectedProjectId":"p1","expectedEpoch":"e1","expectedRevision":7}}"#).unwrap();
        let response = request(&mut state, &mut host, guarded.to_text().as_bytes());
        assert_eq!(response.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(host.song.bpm, 140.0);
        assert_eq!(host.stamp, 8);

        let stale = Json::from_text(r#"{"op":"tempo.set","args":{"bpm":120,"expectedProjectId":"p1","expectedEpoch":"e1","expectedRevision":7}}"#).unwrap();
        let response = request(&mut state, &mut host, stale.to_text().as_bytes());
        assert_eq!(response.get("code").and_then(Json::as_str), Some("changed"));

        let unknown = Json::from_text(r#"{"op":"future.op","args":{}}"#).unwrap();
        let response = request(&mut state, &mut host, unknown.to_text().as_bytes());
        assert_eq!(response.get("code").and_then(Json::as_str), Some("invalid"));
    }

    // RemoteControl.cpp dispatch fences: the device-state hash fence on
    // history refuses a non-string or mismatched hash (C++ requires a string),
    // and a mutation during a mouse gesture is busy while transport.stop
    // (the emergency stop) still works.
    #[test]
    fn history_device_fence_and_mouse_gesture_gate() {
        let mut host = host();
        let mut state = ServerState::new("e1");
        for (hash, ok) in [
            ("123".to_string(), false),
            (format!("\"{}\"", "x".repeat(64)), false),
            (format!("\"{}\"", "d".repeat(64)), true),
        ] {
            let args = Json::from_text(&format!(
                r#"{{"op":"history.undo","args":{{"expectedProjectId":"p1","expectedEpoch":"e1","expectedRevision":7,"expectedDeviceStateHash":{hash}}}}}"#
            ))
            .unwrap();
            let response = request(&mut state, &mut host, args.to_text().as_bytes());
            assert_eq!(response.get("ok").and_then(Json::as_bool), Some(ok), "hash {hash}");
            if !ok {
                assert_eq!(response.get("code").and_then(Json::as_str), Some("changed"));
            }
        }
        host.mouse = true;
        host.playing = true;
        let stop = Json::from_text(r#"{"op":"transport.stop","args":{}}"#).unwrap();
        let response = request(&mut state, &mut host, stop.to_text().as_bytes());
        assert_eq!(response.get("ok").and_then(Json::as_bool), Some(true));
        assert!(!host.playing);
        let guarded = Json::from_text(r#"{"op":"tempo.set","args":{"bpm":140,"expectedProjectId":"p1","expectedEpoch":"e1","expectedRevision":7}}"#).unwrap();
        let response = request(&mut state, &mut host, guarded.to_text().as_bytes());
        assert_eq!(response.get("code").and_then(Json::as_str), Some("busy"), "response");
        assert!(response.get("error").and_then(Json::as_str).unwrap().contains("mouse gesture"));
        assert_eq!(host.song.bpm, Song::default().bpm);
    }
    // End to end: the pattern wrapper is reached through the authenticated server.
    #[test]
    fn loopback_pattern_wrapper() {
        use crate::testing::TestHost;
        let token = "a".repeat(64);
        let listener = TcpListener::bind_loopback().unwrap();
        let port = listener.port().unwrap();
        let server_token = token.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut host = TestHost::new();
            let mut state = ServerState::new("epoch");
            let transport = listener.accept().unwrap();
            let mut connection = Connection::new(transport);
            connection.handle(&mut state, &mut host, &server_token);
            tx.send(host.song.patterns.len()).unwrap();
        });
        let args = Json::from_text(
            r#"{"index":0,"name":"New","expectedProjectId":"project","expectedRevision":9,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        let response = client_request(port, &token, "pattern.create", args);
        assert_eq!(response.get("ok").and_then(Json::as_bool), Some(true));
        server.join().unwrap();
        assert_eq!(rx.recv().unwrap(), 2);
    }

}

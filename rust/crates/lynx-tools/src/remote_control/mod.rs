//! Port of `examples/remote_control.py`: client for the opt-in LYNX Remote
//! Control API.
//!
//! Defaults to read-only status. An edit requires an explicitly saved project
//! snapshot and a JSON Patch file; writes are sent once and are never retried.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

mod base64;
mod crypto;
mod json;
#[cfg(windows)]
mod win_security;

#[cfg(test)]
mod tests;

use json::Value;

pub const PROTOCOL: &str = "lynx-control/1";
const MAX_FRAME: usize = 1024 * 1024;
const MAX_DOCUMENT: usize = 64 * 1024 * 1024;
const DISCOVERY_LIMIT: usize = 16 * 1024;

type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Platform {
    Windows,
    MacOs,
    Unix,
}

fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Unix
    }
}

/// Resolve the discovery file from the environment without touching the disk.
fn resolve_discovery(
    env: impl Fn(&str) -> Option<String>,
    home: &Path,
    platform: Platform,
) -> Result<PathBuf> {
    if let Some(path) = env("LYNX_CONTROL_DISCOVERY") {
        return Ok(PathBuf::from(path));
    }
    if let Some(profile) = env("LYNX_PROFILE_DIR") {
        return Ok(PathBuf::from(profile).join("LYNX/control/connection.json"));
    }
    let folder = match platform {
        Platform::Windows => {
            let appdata = env("APPDATA")
                .ok_or("Set --discovery when APPDATA is unavailable")?;
            PathBuf::from(appdata).join("LYNX")
        }
        Platform::MacOs => home.join("Library/Application Support/LYNX"),
        Platform::Unix => {
            let config = match env("XDG_CONFIG_HOME") {
                Some(value) => PathBuf::from(value),
                None => home.join(".config"),
            };
            let config = if config.is_absolute() {
                config
            } else {
                home.join(".config")
            };
            config.join("LYNX")
        }
    };
    Ok(folder.join("control/connection.json"))
}

fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "Cannot determine the home directory".to_string())
}

fn default_discovery() -> Result<PathBuf> {
    resolve_discovery(
        |key| std::env::var(key).ok(),
        &home_dir()?,
        current_platform(),
    )
}

/// Whether two metadata snapshots describe the same inode (used by the
/// O_NOFOLLOW fallback to reject a path that was a symlink when opened).
#[cfg(unix)]
fn same_file(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    before.dev() == after.dev() && before.ino() == after.ino()
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

#[cfg(unix)]
mod oflags {
    // Linux and Android.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const NOFOLLOW: i32 = 0o400000;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const NONBLOCK: i32 = 0o4000;

    // macOS, iOS and the BSD family.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    pub const NOFOLLOW: i32 = 0x100;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    pub const NONBLOCK: i32 = 0x4;

    // Solaris and illumos.
    #[cfg(any(target_os = "solaris", target_os = "illumos"))]
    pub const NOFOLLOW: i32 = 0x20000;
    #[cfg(any(target_os = "solaris", target_os = "illumos"))]
    pub const NONBLOCK: i32 = 0x80;

    // Other unix targets (anything outside Linux/Android, macOS/iOS, the BSD
    // family and Solaris/illumos): no portable constant is known. private_bytes()
    // falls back to comparing lstat() with the opened descriptor, so a symlink is
    // still refused, at the cost of one extra stat and a small TOCTOU window.
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "solaris",
        target_os = "illumos"
    )))]
    pub const NOFOLLOW: i32 = 0;
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "solaris",
        target_os = "illumos"
    )))]
    pub const NONBLOCK: i32 = 0;

    pub const HAS_NOFOLLOW: bool = NOFOLLOW != 0;
}

fn private_bytes(path: &Path) -> Result<Vec<u8>> {
    if !path.is_absolute() {
        return Err("Discovery path must be absolute".into());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

        // Without O_NOFOLLOW, refuse anything that is not already a regular file
        // and verify after opening that the descriptor is the same inode.
        let before = if oflags::HAS_NOFOLLOW {
            None
        } else {
            Some(
                std::fs::symlink_metadata(path)
                    .map_err(|e| format!("Cannot inspect discovery: {e}"))?,
            )
        };
        if let Some(before) = &before {
            if !before.file_type().is_file() {
                return Err(
                    "Discovery must be a regular file without a symlink".into(),
                );
            }
        }

        let file = OpenOptions::new()
            .read(true)
            .custom_flags(oflags::NOFOLLOW | oflags::NONBLOCK)
            .open(path)
            .map_err(|e| format!("Cannot open the private discovery file: {e}"))?;
        let info = file
            .metadata()
            .map_err(|e| format!("Cannot inspect discovery: {e}"))?;
        if let Some(before) = before {
            if !same_file(&before, &info) {
                return Err(
                    "Discovery must be a regular file without a symlink".into(),
                );
            }
        }
        if !info.file_type().is_file()
            || info.uid() != effective_uid()
            || info.mode() & 0o077 != 0
        {
            return Err(
                "Discovery must be a regular file owned by this user with mode 0600".into(),
            );
        }
        if info.len() > DISCOVERY_LIMIT as u64 {
            return Err("Discovery exceeds 16 KiB".into());
        }
        let mut data = Vec::new();
        file.take(DISCOVERY_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| format!("Cannot read discovery: {e}"))?;
        if data.len() > DISCOVERY_LIMIT {
            return Err("Discovery exceeds 16 KiB".into());
        }
        Ok(data)
    }

    #[cfg(windows)]
    {
        win_security::private_bytes(path, DISCOVERY_LIMIT)
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err("Discovery is not supported on this platform".into())
    }
}

// ---------------------------------------------------------------------------
// Bounded JSON
// ---------------------------------------------------------------------------

fn bounded_json(data: &[u8], limit: usize, depth: usize) -> Result<Value> {
    if data.len() > limit {
        return Err("Server frame exceeds its size bound".into());
    }
    let (mut level, mut quoted, mut escaped) = (0usize, false, false);
    for &byte in data {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else if byte == b'"' {
            quoted = true;
        } else if byte == b'[' || byte == b'{' {
            level += 1;
            if level > depth {
                return Err("Server frame exceeds its nesting bound".into());
            }
        } else if byte == b']' || byte == b'}' {
            if level == 0 {
                return Err("Server frame nesting is invalid".into());
            }
            level -= 1;
        }
    }
    json::parse(data).map_err(|e| format!("Invalid JSON: {e}"))
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

struct DiscoveryRecord {
    port: u16,
    token: String,
}

struct Client {
    record: DiscoveryRecord,
}

impl Client {
    fn from_discovery(path: &Path) -> Result<Client> {
        let data = private_bytes(path)?;
        let record = json::parse(&data).map_err(|e| format!("Invalid discovery JSON: {e}"))?;
        if !matches!(record, Value::Object(_)) {
            return Err("Discovery must be an object".into());
        }
        if record.get("protocol").and_then(Value::as_str) != Some(PROTOCOL)
            || record.get("host").and_then(Value::as_str) != Some("127.0.0.1")
        {
            return Err("Incompatible discovery protocol or address".into());
        }
        let port = record
            .get("port")
            .and_then(Value::as_i64)
            .filter(|port| (1..=65535).contains(port))
            .ok_or("Invalid discovery port")?;
        record
            .get("pid")
            .and_then(Value::as_i64)
            .filter(|pid| *pid > 0)
            .ok_or("Invalid discovery PID")?;
        let token = record
            .get("token")
            .and_then(Value::as_str)
            .filter(|token| crypto::is_lower_hex(token, 64))
            .ok_or("Invalid discovery credential format")?
            .to_string();
        Ok(Client {
            record: DiscoveryRecord {
                port: port as u16,
                token,
            },
        })
    }

    fn call(&self, operation: &str, args: Option<&Value>, write: bool) -> Result<Value> {
        let token = &self.record.token;
        let nonce = random_nonce();
        let proof = |role: &str, server: &str| -> String {
            let message = format!("{PROTOCOL}\n{role}\n{nonce}\n{server}");
            crypto::to_hex(&crypto::hmac_sha256(token.as_bytes(), message.as_bytes()))
        };

        let address = SocketAddr::from(([127, 0, 0, 1], self.record.port));
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
            .map_err(|e| format!("Cannot connect to the LYNX control server: {e}"))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        let mut writer = stream
            .try_clone()
            .map_err(|e| format!("Cannot open the control connection: {e}"))?;
        let mut reader = BufReader::new(stream);

        send_value(
            &mut writer,
            &json::Value::Object(vec![
                ("type".into(), Value::Str("hello".into())),
                ("protocol".into(), Value::Str(PROTOCOL.into())),
                ("nonce".into(), Value::Str(nonce.clone())),
            ]),
            1024,
        )?;

        let challenge = read_frame(&mut reader, 1024, 8)?;
        let server = challenge
            .get("nonce")
            .and_then(Value::as_str)
            .filter(|value| crypto::is_lower_hex(value, 32))
            .ok_or("Invalid server challenge")?;
        if challenge.get("type").and_then(Value::as_str) != Some("challenge")
            || challenge.get("protocol").and_then(Value::as_str) != Some(PROTOCOL)
        {
            return Err("Invalid server challenge".into());
        }
        let server_proof = challenge
            .get("proof")
            .and_then(Value::as_str)
            .ok_or("Invalid server challenge")?;
        if !crypto::constant_time_eq(server_proof, &proof("server", server)) {
            return Err(
                "Server proof failed; no client proof or operation was sent".into(),
            );
        }

        send_value(
            &mut writer,
            &json::Value::Object(vec![
                ("type".into(), Value::Str("auth".into())),
                ("proof".into(), Value::Str(proof("client", server))),
            ]),
            1024,
        )?;

        let ready = read_frame(&mut reader, 1024, 8)?;
        if ready.get("type").and_then(Value::as_str) != Some("ready")
            || ready.get("protocol").and_then(Value::as_str) != Some(PROTOCOL)
        {
            return Err("Client authentication refused".into());
        }

        writer
            .set_read_timeout(Some(Duration::from_secs(70)))
            .map_err(|e| e.to_string())?;
        writer
            .set_write_timeout(Some(Duration::from_secs(70)))
            .map_err(|e| e.to_string())?;

        let request = json::Value::Object(vec![
            ("op".into(), Value::Str(operation.into())),
            (
                "args".into(),
                args.cloned().unwrap_or_else(|| Value::Object(Vec::new())),
            ),
        ]);

        let exchange = (|| -> Result<Value> {
            send_value(&mut writer, &request, MAX_FRAME)?;
            read_frame(&mut reader, MAX_FRAME, 64)
        })();

        let response = match exchange {
            Ok(response) => response,
            Err(error) => {
                if write {
                    return Err(
                        "The write outcome may be unknown. Inspect the project before any retry."
                            .into(),
                    );
                }
                return Err(error);
            }
        };

        if response.get("ok").and_then(Value::as_bool) != Some(true) {
            let mut message = match response.get("error") {
                Some(Value::Str(text)) => text.clone(),
                Some(other) => json::to_compact(other),
                None => "Operation failed".to_string(),
            }
            .replace(token.as_str(), "[redacted]");
            if response.get("uncertain").and_then(Value::as_bool) == Some(true) {
                message.push_str(" Inspect the project; do not repeat this write blindly.");
            }
            return Err(message);
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| "Server response has no result".into())
    }

    fn read_project(&self) -> Result<(Vec<u8>, Value)> {
        let mut request = Value::Object(Vec::new());
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        let mut expected: Option<Value> = None;
        let mut size = 0usize;

        loop {
            let page = self.call("project.read", Some(&request), false)?;
            let identity = identity_of(&page)?;
            if let Some(previous) = &expected {
                if *previous != identity {
                    return Err("Project pages changed snapshot identity".into());
                }
            }
            expected = Some(identity);

            if page.get("encoding").and_then(Value::as_str) != Some("base64")
                || page.get("offset").and_then(Value::as_i64) != Some(size as i64)
            {
                return Err("Invalid project page offset/encoding".into());
            }
            let total = page
                .get("totalBytes")
                .and_then(Value::as_i64)
                .filter(|total| (0..=MAX_DOCUMENT as i64).contains(total))
                .ok_or("Invalid project size")?;
            let data = page
                .get("data")
                .and_then(Value::as_str)
                .ok_or("Invalid project page data")?;
            let chunk = base64::decode(data)
                .map_err(|_| "Invalid project page encoding".to_string())?;
            if chunk.len() > 65536 {
                return Err("Oversized project page".into());
            }
            size += chunk.len();
            if size > total as usize {
                return Err("Project pages exceed declared document size".into());
            }
            let chunk_empty = chunk.is_empty();
            chunks.push(chunk);

            match page.get("nextOffset") {
                None => {
                    if size != total as usize {
                        return Err("Incomplete project document".into());
                    }
                    break;
                }
                Some(next) => {
                    if chunk_empty || next.as_i64() != Some(size as i64) {
                        return Err("Project page made no progress".into());
                    }
                    request = Value::Object(vec![
                        (
                            "snapshotId".into(),
                            page.get("snapshotId").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "expectedDocumentHash".into(),
                            page.get("documentHash").cloned().unwrap_or(Value::Null),
                        ),
                        ("offset".into(), Value::Int(size as i64)),
                    ]);
                }
            }
        }

        let document: Vec<u8> = chunks.concat();
        let metadata = expected.expect("at least one page");
        let document_hash = metadata
            .get("documentHash")
            .and_then(Value::as_str)
            .ok_or("Invalid project document hash")?;
        if crypto::to_hex(&crypto::sha256(&document)) != document_hash {
            return Err("Project document hash differs".into());
        }
        bounded_json(&document, MAX_DOCUMENT, 64)?;
        Ok((document, metadata))
    }
}

fn identity_of(page: &Value) -> Result<Value> {
    let mut entries = Vec::new();
    for key in [
        "snapshotId",
        "documentHash",
        "projectId",
        "controlEpoch",
        "revision",
        "totalBytes",
    ] {
        let value = page
            .get(key)
            .cloned()
            .ok_or_else(|| format!("Project page lacks {key}"))?;
        entries.push((key.to_string(), value));
    }
    Ok(Value::Object(entries))
}

fn send_value(writer: &mut TcpStream, value: &Value, limit: usize) -> Result<()> {
    let mut data = json::to_compact(value).into_bytes();
    if data.len() > limit {
        return Err("Request exceeds its size bound".into());
    }
    data.push(b'\n');
    writer
        .write_all(&data)
        .map_err(|e| format!("Cannot send the control request: {e}"))
}

fn read_frame(reader: &mut BufReader<TcpStream>, limit: usize, depth: usize) -> Result<Value> {
    let mut data = Vec::new();
    reader
        .by_ref()
        .take(limit as u64 + 2)
        .read_until(b'\n', &mut data)
        .map_err(|e| format!("Cannot read the server frame: {e}"))?;
    if !data.ends_with(b"\n") {
        return Err("Missing or oversized server frame".into());
    }
    data.pop();
    let value = bounded_json(&data, limit, depth)?;
    if !matches!(value, Value::Object(_)) {
        return Err("Server frame must be an object".into());
    }
    Ok(value)
}

fn random_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let mut bytes = [0u8; 16];
    for (index, chunk) in bytes.chunks_mut(8).enumerate() {
        // RandomState is seeded from OS entropy by the standard library.
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(now);
        hasher.write_u32(pid);
        hasher.write_usize(index);
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    crypto::to_hex(&bytes)
}

// ---------------------------------------------------------------------------
// Output files
// ---------------------------------------------------------------------------

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    };
    #[cfg(not(unix))]
    let file = OpenOptions::new().write(true).create_new(true).open(path);

    let mut file =
        file.map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    file.write_all(data)
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum Command {
    Status,
    Describe,
    Stop,
    Changes { from_revision: i64 },
    Read { output: PathBuf, metadata: PathBuf },
    Edit { snapshot: PathBuf, patch: PathBuf },
}

struct Options {
    discovery: Option<PathBuf>,
    command: Command,
}

const USAGE: &str = "\
usage: remote_control [--discovery PATH] [command]

commands:
  status (default)          Show the control server status
  describe                  Describe the control API
  stop                      Stop the control transport
  changes --from-revision N List project changes after a revision
  read --output FILE --metadata FILE
                            Save a complete project snapshot and its edit fence
  edit --snapshot FILE --patch FILE
                            Apply a JSON Patch to a saved snapshot";

fn parse_args(args: &[String]) -> std::result::Result<Option<Options>, String> {
    let mut index = 0;
    let mut discovery = None;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--discovery" {
            index += 1;
            let value = args.get(index).ok_or("--discovery needs a path")?;
            discovery = Some(PathBuf::from(value));
            index += 1;
        } else if let Some(value) = arg.strip_prefix("--discovery=") {
            discovery = Some(PathBuf::from(value));
            index += 1;
        } else if arg == "-h" || arg == "--help" {
            return Ok(None);
        } else {
            break;
        }
    }

    let rest = &args[index..];
    if rest.is_empty() {
        return Ok(Some(Options {
            discovery,
            command: Command::Status,
        }));
    }

    let command = match rest[0].as_str() {
        "status" | "describe" | "stop" => {
            if rest[1..].iter().any(|arg| arg == "-h" || arg == "--help") {
                return Ok(None);
            }
            if let Some(extra) = rest.get(1) {
                return Err(format!("unrecognized argument: {extra}"));
            }
            match rest[0].as_str() {
                "status" => Command::Status,
                "describe" => Command::Describe,
                _ => Command::Stop,
            }
        }
        "changes" => {
            let mut from_revision = None;
            let mut position = 1;
            while position < rest.len() {
                let arg = rest[position].as_str();
                if let Some(value) = arg.strip_prefix("--from-revision=") {
                    from_revision = Some(
                        value
                            .parse::<i64>()
                            .map_err(|_| "invalid int value for --from-revision")?,
                    );
                } else if arg == "--from-revision" {
                    position += 1;
                    let value = rest.get(position).ok_or("--from-revision needs a value")?;
                    from_revision = Some(
                        value
                            .parse::<i64>()
                            .map_err(|_| "invalid int value for --from-revision")?,
                    );
                } else {
                    return Err(format!("unrecognized argument: {arg}"));
                }
                position += 1;
            }
            Command::Changes {
                from_revision: from_revision.ok_or("--from-revision is required")?,
            }
        }
        "read" => {
            let (output, metadata) = parse_two_paths(&rest[1..], "--output", "--metadata")?;
            Command::Read { output, metadata }
        }
        "edit" => {
            let (snapshot, patch) = parse_two_paths(&rest[1..], "--snapshot", "--patch")?;
            Command::Edit { snapshot, patch }
        }
        "-h" | "--help" => return Ok(None),
        other => return Err(format!("invalid choice: {other}")),
    };
    Ok(Some(Options { discovery, command }))
}

fn parse_two_paths(
    args: &[String],
    first: &str,
    second: &str,
) -> std::result::Result<(PathBuf, PathBuf), String> {
    let mut first_value = None;
    let mut second_value = None;
    let mut position = 0;
    while position < args.len() {
        let flag = args[position].as_str();
        position += 1;
        let (flag, value) = if let Some(value) = flag.strip_prefix(&format!("{first}=")) {
            (first, value.to_string())
        } else if let Some(value) = flag.strip_prefix(&format!("{second}=")) {
            (second, value.to_string())
        } else {
            let value = args
                .get(position)
                .ok_or_else(|| format!("{flag} needs a value"))?
                .clone();
            position += 1;
            (flag, value)
        };
        if flag == first {
            first_value = Some(PathBuf::from(value));
        } else if flag == second {
            second_value = Some(PathBuf::from(value));
        } else {
            return Err(format!("unrecognized argument: {flag}"));
        }
    }
    Ok((
        first_value.ok_or_else(|| format!("{first} is required"))?,
        second_value.ok_or_else(|| format!("{second} is required"))?,
    ))
}

fn execute(options: Options) -> Result<()> {
    let discovery = match options.discovery {
        Some(path) => path,
        None => default_discovery()?,
    };
    let client = Client::from_discovery(&discovery)?;

    match options.command {
        Command::Read { output, metadata } => {
            let (document, metadata_value) = client.read_project()?;
            if output.exists() || metadata.exists() {
                return Err("Choose new output and metadata file names".into());
            }
            write_new(&output, &document)?;
            let mut text = json::to_pretty(&metadata_value);
            text.push('\n');
            write_new(&metadata, text.as_bytes())?;
            println!("Saved a complete project snapshot and its edit fence.");
        }
        Command::Edit { snapshot, patch } => {
            let metadata_data = std::fs::read(&snapshot)
                .map_err(|e| format!("Cannot read {}: {e}", snapshot.display()))?;
            let metadata = json::parse(&metadata_data)
                .map_err(|e| format!("Invalid snapshot metadata: {e}"))?;
            let patch_data = std::fs::read(&patch)
                .map_err(|e| format!("Cannot read {}: {e}", patch.display()))?;
            let patch = bounded_json(&patch_data, MAX_FRAME - 4096, 64)?;
            if patch
                .as_array()
                .filter(|operations| (1..=128).contains(&operations.len()))
                .is_none()
            {
                return Err("Patch must contain 1..128 operations".into());
            }
            let field = |key: &str| {
                metadata
                    .get(key)
                    .cloned()
                    .ok_or_else(|| format!("Snapshot metadata lacks {key}"))
            };
            let args = Value::Object(vec![
                ("snapshotId".into(), field("snapshotId")?),
                (
                    "expectedDocumentHash".into(),
                    field("documentHash")?,
                ),
                ("patch".into(), patch),
                ("expectedProjectId".into(), field("projectId")?),
                ("expectedEpoch".into(), field("controlEpoch")?),
                ("expectedRevision".into(), field("revision")?),
            ]);
            let result = client.call("project.edit", Some(&args), true)?;
            println!("{}", json::to_pretty(&result));
        }
        Command::Describe => {
            let result = client.call("api.describe", None, false)?;
            println!("{}", json::to_pretty(&result));
        }
        Command::Changes { from_revision } => {
            let args = Value::Object(vec![(
                "fromRevision".into(),
                Value::Int(from_revision),
            )]);
            let result = client.call("changes", Some(&args), false)?;
            println!("{}", json::to_pretty(&result));
        }
        Command::Stop => {
            let result = client.call("transport.stop", None, true)?;
            println!("{}", json::to_pretty(&result));
        }
        Command::Status => {
            let result = client.call("status", None, false)?;
            println!("{}", json::to_pretty(&result));
        }
    }
    Ok(())
}

/// Run the CLI with the given arguments (without the program name) and return
/// the process exit code.
pub fn run(args: impl Iterator<Item = String>) -> i32 {
    let args: Vec<String> = args.collect();
    let options = match parse_args(&args) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return 0;
        }
        Err(error) => {
            eprintln!("{error}");
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match execute(options) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

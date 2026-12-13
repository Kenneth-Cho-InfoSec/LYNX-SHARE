//! The remote-control listener and its wire protocol. Port of the transport of
//! `src/engine/RemoteControl.cpp` (handshake, framing, request validation, discovery).
//!
//! Boundary: the operations that edit the engine are the `Control` trait. In the C++ they run on
//! the message thread against `AudioEngine`; here the caller supplies them, so the protocol can
//! be tested with a fake client and no engine. Project-document staging lives in
//! `RemoteProjectControl.{h,cpp}` and needs the project document (not ported).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::json::Json;
use crate::remote_auth::{constant_time_equal, is_lower_hex, proof};
use crate::remote_files::{random_token, remove_discovery_if_owned, write_discovery};
use crate::remote_json::within_nesting_limit;

pub const PROTOCOL: &str = "lynx-control/1";
pub const MAX_MESSAGE: usize = 1024 * 1024;
pub const MAX_HANDSHAKE: usize = 1024;
const IO_SLICE: Duration = Duration::from_millis(50);

/// A control operation's failure: the message, its code and whether the change may have run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlError {
    pub message: String,
    pub code: String,
    pub uncertain: bool,
}

impl ControlError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: "invalid".into(), uncertain: false }
    }

    pub fn new(message: impl Into<String>, code: impl Into<String>, uncertain: bool) -> Self {
        Self { message: message.into(), code: code.into(), uncertain }
    }
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ControlError {}

/// What a request's operation does. `args` is always a JSON object.
pub trait Control {
    fn dispatch(&mut self, op: &str, args: &Json) -> Result<Json, ControlError>;
}

fn success(result: Json) -> Json {
    Json::Object(vec![("ok".into(), Json::Bool(true)), ("result".into(), result)])
}

fn failure(error: &str, code: &str, uncertain: bool) -> Json {
    Json::Object(vec![
        ("ok".into(), Json::Bool(false)),
        ("error".into(), Json::String(error.to_owned())),
        ("code".into(), Json::String(code.to_owned())),
        ("uncertain".into(), Json::Bool(uncertain)),
    ])
}

fn retryable(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

fn read_line(stream: &mut TcpStream, pending: &mut Vec<u8>, limit: usize, deadline: Instant) -> Option<String> {
    while Instant::now() < deadline {
        if let Some(newline) = pending.iter().position(|&c| c == b'\n') {
            if newline > limit {
                return None;
            }
            let line = pending.drain(..=newline).collect::<Vec<u8>>();
            return String::from_utf8(line[..newline].to_vec()).ok();
        }
        if pending.len() > limit {
            return None;
        }
        let amount = (limit + 1 - pending.len()).min(4096);
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk[..amount]) {
            Ok(0) => return None,
            Ok(n) => pending.extend_from_slice(&chunk[..n]),
            Err(e) if retryable(&e) => continue,
            Err(_) => return None,
        }
    }
    None
}

fn write_frame(stream: &mut TcpStream, value: &Json, limit: usize, deadline: Instant) -> bool {
    let mut output = value.to_text().into_bytes();
    if output.len() > limit {
        return false;
    }
    output.push(b'\n');
    let mut sent = 0;
    while sent < output.len() && Instant::now() < deadline {
        match stream.write(&output[sent..]) {
            Ok(0) => return false,
            Ok(n) => sent += n,
            Err(e) if retryable(&e) => continue,
            Err(_) => return false,
        }
    }
    sent == output.len()
}

/// The mutual `lynx-control/1` handshake: hello (client nonce), challenge (server nonce and
/// proof), auth (client proof), ready.
pub fn authenticate(stream: &mut TcpStream, token: &str, pending: &mut Vec<u8>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    let Some(line) = read_line(stream, pending, MAX_HANDSHAKE, deadline) else {
        return false;
    };
    if !within_nesting_limit(line.as_bytes(), 8) {
        return false;
    }
    let Ok(hello) = Json::from_text(&line) else {
        return false;
    };
    let valid = hello.as_object().is_some_and(|o| {
        o.len() == 3
            && hello.get("type").and_then(Json::as_str) == Some("hello")
            && hello.get("protocol").and_then(Json::as_str) == Some(PROTOCOL)
            && hello.get("nonce").and_then(Json::as_str).is_some_and(|n| is_lower_hex(n, 32))
    });
    if !valid {
        return false;
    }
    let client_nonce = hello.get("nonce").and_then(Json::as_str).unwrap().to_owned();
    let Ok(full_nonce) = random_token() else {
        return false; // never continue with a predictable nonce
    };
    let server_nonce = full_nonce[..32].to_owned();
    let challenge = Json::Object(vec![
        ("type".into(), Json::String("challenge".into())),
        ("protocol".into(), Json::String(PROTOCOL.into())),
        ("nonce".into(), Json::String(server_nonce.clone())),
        ("proof".into(), Json::String(proof(token, "server", &client_nonce, &server_nonce))),
    ]);
    if !write_frame(stream, &challenge, MAX_HANDSHAKE, deadline) {
        return false;
    }
    let Some(line) = read_line(stream, pending, MAX_HANDSHAKE, deadline) else {
        return false;
    };
    if !within_nesting_limit(line.as_bytes(), 8) {
        return false;
    }
    let Ok(auth) = Json::from_text(&line) else {
        return false;
    };
    let valid = auth.as_object().is_some_and(|o| {
        o.len() == 2 && auth.get("type").and_then(Json::as_str) == Some("auth") && auth.get("proof").and_then(Json::as_str).is_some()
    });
    if !valid {
        return false;
    }
    let supplied = auth.get("proof").and_then(Json::as_str).unwrap();
    if !is_lower_hex(supplied, 64) || !constant_time_equal(supplied, &proof(token, "client", &client_nonce, &server_nonce)) {
        return false;
    }
    write_frame(
        stream,
        &Json::Object(vec![("type".into(), Json::String("ready".into())), ("protocol".into(), Json::String(PROTOCOL.into()))]),
        MAX_HANDSHAKE,
        deadline,
    )
}

/// Answers one authenticated request. The wire bytes are validated before parsing; a request is
/// exactly `{op, args}` (never a token) with `op` at most 100 characters and `args` an object.
pub fn request(bytes: &[u8], control: &mut dyn Control) -> Json {
    if !within_nesting_limit(bytes, 64) {
        return failure("Request is invalid UTF-8 or exceeds the JSON nesting limit", "invalid", false);
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return failure("Request is invalid UTF-8 or exceeds the JSON nesting limit", "invalid", false);
    };
    let Ok(input) = Json::from_text(text) else {
        return failure("Invalid JSON request", "invalid", false);
    };
    let valid = input.as_object().is_some_and(|o| {
        o.len() == 2
            && !input.has("token")
            && input.get("op").and_then(Json::as_str).is_some_and(|op| op.chars().count() <= 100)
            && input.get("args").and_then(Json::as_object).is_some()
    });
    if !valid {
        if input.as_object().is_none() {
            return failure("Invalid JSON request", "invalid", false);
        }
        if input.as_object().is_some_and(|o| o.len() != 2 || input.has("token")) {
            return failure("Authenticated requests require only op and args", "invalid", false);
        }
        return failure("Request needs an operation string and an args object", "invalid", false);
    }
    let op = input.get("op").and_then(Json::as_str).unwrap();
    let args = input.get("args").unwrap();
    match control.dispatch(op, args) {
        Ok(result) => success(result),
        Err(e) => failure(&e.message, &e.code, e.uncertain),
    }
}

/// Serves one connection: handshake, one request, one response.
pub fn handle_connection(stream: &mut TcpStream, token: &str, control: &mut dyn Control) {
    let _ = stream.set_read_timeout(Some(IO_SLICE));
    let _ = stream.set_write_timeout(Some(IO_SLICE));
    let mut pending = Vec::new();
    if !authenticate(stream, token, &mut pending) {
        let _ = write_frame(
            stream,
            &failure("Authentication failed; lynx-control/1 mutual authentication is required", "invalid", false),
            MAX_HANDSHAKE,
            Instant::now() + Duration::from_millis(500),
        );
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut response = match read_line(stream, &mut pending, MAX_MESSAGE, deadline) {
        Some(line) => request(line.as_bytes(), control),
        None => failure("Authenticated request exceeded its byte or time limit", "invalid", false),
    };
    if response.to_text().len() > MAX_MESSAGE {
        response = failure("Response exceeds 1 MiB; request a smaller collection", "invalid", false);
    }
    write_frame(stream, &response, MAX_MESSAGE, Instant::now() + Duration::from_secs(2));
}

/// A loopback listener with its discovery record. Dropping it removes that record when it is
/// still ours.
pub struct Server {
    listener: TcpListener,
    pub token: String,
    discovery: PathBuf,
}

impl Server {
    /// Listens on an ephemeral loopback port and publishes `discovery` (a private record with the
    /// protocol, host, port, token, pid and version).
    pub fn bind(discovery: &Path) -> Result<Server, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| "Cannot create the remote-control loopback listener".to_owned())?;
        let token = random_token()?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let record = Json::Object(vec![
            ("protocol".into(), Json::String(PROTOCOL.into())),
            ("host".into(), Json::String("127.0.0.1".into())),
            ("port".into(), Json::Number(port as f64)),
            ("token".into(), Json::String(token.clone())),
            ("pid".into(), Json::Number(std::process::id() as f64)),
            ("appVersion".into(), Json::String(env!("CARGO_PKG_VERSION").into())),
        ]);
        write_discovery(discovery, &record.to_text())?;
        Ok(Server { listener, token, discovery: discovery.to_path_buf() })
    }

    pub fn port(&self) -> u16 {
        self.listener.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    pub fn discovery(&self) -> &Path {
        &self.discovery
    }

    /// Accepts and serves one connection.
    pub fn handle_next(&self, control: &mut dyn Control) -> std::io::Result<()> {
        let (mut stream, _) = self.listener.accept()?;
        handle_connection(&mut stream, &self.token, control);
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // A second LYNX may have replaced this record; never remove its file.
        let _ = remove_discovery_if_owned(&self.discovery, &self.token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream as Client;
    use std::thread;

    struct Fake {
        calls: u32,
    }

    impl Control for Fake {
        fn dispatch(&mut self, op: &str, args: &Json) -> Result<Json, ControlError> {
            self.calls += 1;
            match op {
                "status" => Ok(Json::Object(vec![
                    ("bpm".into(), Json::Number(120.0)),
                    ("channels".into(), Json::Number(args.get("channels").and_then(Json::as_f64).unwrap_or(0.0))),
                ])),
                "slow" => Err(ControlError::new("LYNX did not answer in time; the change may have run", "uncertain", true)),
                _ => Err(ControlError::invalid("Unknown operation")),
            }
        }
    }

    fn read_frame(stream: &mut Client) -> Json {
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buffer[..n]);
            if let Some(at) = bytes.iter().position(|&c| c == b'\n') {
                return Json::from_text(std::str::from_utf8(&bytes[..at]).unwrap()).unwrap();
            }
        }
    }

    fn send_frame(stream: &mut Client, value: &Json) {
        let mut bytes = value.to_text().into_bytes();
        bytes.push(b'\n');
        stream.write_all(&bytes).unwrap();
    }

    fn handshake(stream: &mut Client, token: &str, client_nonce: &str) -> bool {
        send_frame(
            stream,
            &Json::Object(vec![
                ("type".into(), Json::String("hello".into())),
                ("protocol".into(), Json::String(PROTOCOL.into())),
                ("nonce".into(), Json::String(client_nonce.into())),
            ]),
        );
        let challenge = read_frame(stream);
        let nonce = challenge.get("nonce").and_then(Json::as_str).unwrap();
        assert_eq!(
            challenge.get("proof").and_then(Json::as_str).unwrap(),
            proof(token, "server", client_nonce, nonce),
            "the server proof must be the transcript"
        );
        send_frame(
            stream,
            &Json::Object(vec![
                ("type".into(), Json::String("auth".into())),
                ("proof".into(), Json::String(proof(token, "client", client_nonce, nonce))),
            ]),
        );
        read_frame(stream).get("type").and_then(Json::as_str) == Some("ready")
    }

    #[test]
    fn a_fake_client_authenticates_and_gets_its_result() {
        let dir = std::env::temp_dir().join(format!("lynx-remote-{}", random_token().unwrap()));
        let discovery = dir.join("connection.json");
        let server = Server::bind(&discovery).unwrap();
        let port = server.port();
        let token = server.token.clone();
        let client = thread::spawn(move || {
            let mut stream = Client::connect(("127.0.0.1", port)).unwrap();
            assert!(handshake(&mut stream, &token, &"0123456789abcdef0123456789abcdef"));
            send_frame(
                &mut stream,
                &Json::Object(vec![
                    ("op".into(), Json::String("status".into())),
                    ("args".into(), Json::Object(vec![("channels".into(), Json::Number(3.0))])),
                ]),
            );
            read_frame(&mut stream)
        });
        let mut fake = Fake { calls: 0 };
        server.handle_next(&mut fake).unwrap();
        let response = client.join().unwrap();
        assert_eq!(response.get("ok"), Some(&Json::Bool(true)));
        let result = response.get("result").unwrap();
        assert_eq!(result.get("channels").and_then(Json::as_f64), Some(3.0));
        assert_eq!(fake.calls, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_token_is_refused() {
        let dir = std::env::temp_dir().join(format!("lynx-remote-{}", random_token().unwrap()));
        let discovery = dir.join("connection.json");
        let server = Server::bind(&discovery).unwrap();
        let port = server.port();
        let client = thread::spawn(move || {
            let mut stream = Client::connect(("127.0.0.1", port)).unwrap();
            let client_nonce = "0".repeat(32);
            send_frame(
                &mut stream,
                &Json::Object(vec![
                    ("type".into(), Json::String("hello".into())),
                    ("protocol".into(), Json::String(PROTOCOL.into())),
                    ("nonce".into(), Json::String(client_nonce.clone())),
                ]),
            );
            let challenge = read_frame(&mut stream);
            let nonce = challenge.get("nonce").and_then(Json::as_str).unwrap();
            // The client cannot verify the server with a token it does not know; it still answers.
            send_frame(
                &mut stream,
                &Json::Object(vec![
                    ("type".into(), Json::String("auth".into())),
                    ("proof".into(), Json::String(proof(&"f".repeat(64), "client", &client_nonce, nonce))),
                ]),
            );
            read_frame(&mut stream)
        });
        let mut fake = Fake { calls: 0 };
        server.handle_next(&mut fake).unwrap();
        let response = client.join().unwrap();
        assert_eq!(response.get("ok"), Some(&Json::Bool(false)));
        assert!(response.get("error").and_then(Json::as_str).unwrap().contains("Authentication failed"));
        assert_eq!(fake.calls, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_are_validated() {
        let mut fake = Fake { calls: 0 };
        let refuses = |bytes: &str| {
            let mut fake = Fake { calls: 0 };
            let r = request(bytes.as_bytes(), &mut fake);
            assert_eq!(r.get("ok"), Some(&Json::Bool(false)), "{bytes}");
            assert_eq!(fake.calls, 0, "{bytes}");
        };
        refuses(r#"{"op":"status","args":{},"token":"x"}"#);
        refuses(r#"{"op":"status"}"#);
        refuses(r#"{"op":"status","args":[]}"#);
        refuses(r#"{"op":"status","args":{},"extra":1}"#);
        refuses(&format!(r#"{{"op":"{}","args":{{}}}}"#, "x".repeat(101)));
        refuses("not json");
        // over-deep JSON is refused before parsing
        refuses(&format!("{}0{}", "[".repeat(65), "]".repeat(65)));

        let ok = request(br#"{"op":"status","args":{}}"#, &mut fake);
        assert_eq!(ok.get("ok"), Some(&Json::Bool(true)));
        assert_eq!(fake.calls, 1);

        let uncertain = request(br#"{"op":"slow","args":{}}"#, &mut fake);
        assert_eq!(uncertain.get("code").and_then(Json::as_str), Some("uncertain"));
        assert_eq!(uncertain.get("uncertain"), Some(&Json::Bool(true)));
    }

    #[test]
    fn discovery_is_published_and_removed() {
        let dir = std::env::temp_dir().join(format!("lynx-remote-{}", random_token().unwrap()));
        let discovery = dir.join("connection.json");
        let server = Server::bind(&discovery).unwrap();
        let record = Json::from_text(&std::fs::read_to_string(&discovery).unwrap()).unwrap();
        assert_eq!(record.get("port").and_then(Json::as_f64), Some(server.port() as f64));
        assert_eq!(record.get("token").and_then(Json::as_str), Some(server.token.as_str()));
        assert_eq!(record.get("protocol").and_then(Json::as_str), Some(PROTOCOL));
        drop(server);
        assert!(!discovery.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

use super::*;
use super::{base64, crypto, json};
use json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lynx-rc-{tag}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    move |key| map.get(key).cloned()
}

// ---------------------------------------------------------------------------
// Primitives
// ---------------------------------------------------------------------------

#[test]
fn sha256_known_vectors() {
    assert_eq!(
        crypto::to_hex(&crypto::sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        crypto::to_hex(&crypto::sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        crypto::to_hex(&crypto::sha256(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn hmac_known_vectors() {
    // RFC 4231 test cases 1 and 2.
    assert_eq!(
        crypto::to_hex(&crypto::hmac_sha256(&[0x0b; 20], b"Hi There")),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    assert_eq!(
        crypto::to_hex(&crypto::hmac_sha256(
            b"Jefe",
            b"what do ya want for nothing?"
        )),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

#[test]
fn hex_helpers() {
    assert_eq!(crypto::to_hex(&[0x00, 0xab, 0xff]), "00abff");
    assert!(crypto::is_lower_hex("00abff", 6));
    assert!(!crypto::is_lower_hex("00ABFF", 6));
    assert!(!crypto::is_lower_hex("00abf", 6));
    assert!(crypto::constant_time_eq("abcd", "abcd"));
    assert!(!crypto::constant_time_eq("abcd", "abce"));
    assert!(!crypto::constant_time_eq("abc", "abcd"));
}

#[test]
fn base64_round_trips() {
    let vectors = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];
    for (plain, encoded) in vectors {
        assert_eq!(base64::encode(plain.as_bytes()), encoded);
        assert_eq!(base64::decode(encoded).unwrap(), plain.as_bytes());
    }
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(base64::decode(&base64::encode(&all)).unwrap(), all);

    assert!(base64::decode("Zm9v!").is_err());
    assert!(base64::decode("Zg=").is_err());
    assert!(base64::decode("Z===").is_err());
    assert!(base64::decode("=AAA").is_err());
    assert!(base64::decode("Zm9vYg=A").is_err());
}

#[test]
fn json_parse_and_serialize() {
    let value = json::parse(
        br#"{"a":[1,2.5,true,null,"x\n\"y\""],"b":{"c":"\u00e9","d":"\ud83d\ude00"}}"#,
    )
    .unwrap();
    assert_eq!(
        json::to_compact(&value),
        "{\"a\":[1,2.5,true,null,\"x\\n\\\"y\\\"\"],\"b\":{\"c\":\"é\",\"d\":\"😀\"}}"
    );
    assert_eq!(json::parse(json::to_compact(&value).as_bytes()).unwrap(), value);

    let pretty = json::parse(br#"{"a":1,"b":[true]}"#).unwrap();
    assert_eq!(
        json::to_pretty(&pretty),
        "{\n  \"a\": 1,\n  \"b\": [\n    true\n  ]\n}"
    );

    // Duplicate keys keep the first position and the last value, like json.loads.
    let duplicate = json::parse(br#"{"a":1,"a":2,"b":3}"#).unwrap();
    assert_eq!(duplicate.get("a").and_then(Value::as_i64), Some(2));
    assert_eq!(json::to_compact(&duplicate), "{\"a\":2,\"b\":3}");
}

#[test]
fn json_keeps_large_integers_exact() {
    for text in [
        "18446744073709551616",
        "-9223372036854775809",
        "1234567890123456789012345678901234567890",
    ] {
        let value = json::parse(text.as_bytes()).unwrap();
        assert!(matches!(value, Value::BigInt(_)), "{text} became {value:?}");
        assert_eq!(value.as_i64(), None);
        assert_eq!(json::to_compact(&value), text);
    }
    // Values that fit stay i64.
    assert_eq!(
        json::parse(b"9223372036854775807").unwrap(),
        Value::Int(i64::MAX)
    );
}

#[test]
fn json_float_formatting_matches_python_repr() {
    let cases = [
        (0.0, "0.0"),
        (-0.0, "-0.0"),
        (2.5, "2.5"),
        (1.0, "1.0"),
        (100.0, "100.0"),
        (123400.0, "123400.0"),
        (1e15, "1000000000000000.0"),
        (1e16, "1e+16"),
        (1.5e16, "1.5e+16"),
        (0.0001, "0.0001"),
        (1e-5, "1e-05"),
        (1.5e-7, "1.5e-07"),
        (1.2345678901234567e20, "1.2345678901234567e+20"),
    ];
    for (number, expected) in cases {
        assert_eq!(
            json::to_compact(&Value::Float(number)),
            expected,
            "for {number:?}"
        );
    }
}

#[test]
fn json_strings_keep_utf8() {
    let text = "héllo 😀 日本語";
    let value = Value::Str(text.into());
    assert_eq!(json::to_compact(&value), format!("\"{text}\""));
    assert_eq!(json::parse(json::to_compact(&value).as_bytes()).unwrap(), value);
    // Control characters are still escaped as valid JSON requires.
    assert_eq!(json::to_compact(&Value::Str("\u{1}\n".into())), "\"\\u0001\\n\"");
}

#[test]
fn bounded_json_limits() {
    assert!(bounded_json(b"[[1]]", 1024, 2).is_ok());
    let depth_error = bounded_json(b"[[[1]]]", 1024, 2).unwrap_err();
    assert!(depth_error.contains("nesting"), "{depth_error}");
    assert!(bounded_json(b"]", 1024, 8).is_err());
    assert!(bounded_json(b"\"12345\"", 4, 8).is_err());
    assert!(bounded_json(b"{\"a\":}", 1024, 8).is_err());
    // Brackets inside strings do not count towards the nesting bound.
    assert!(bounded_json(br#"{"a":"[[[[["}"#, 1024, 1).is_ok());
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[test]
fn discovery_path_rules() {
    let home = Path::new("/home/user");

    assert_eq!(
        resolve_discovery(
            env_map(&[("LYNX_CONTROL_DISCOVERY", "/tmp/custom.json")]),
            home,
            Platform::Unix
        )
        .unwrap(),
        PathBuf::from("/tmp/custom.json")
    );
    assert_eq!(
        resolve_discovery(
            env_map(&[("LYNX_PROFILE_DIR", "/profile")]),
            home,
            Platform::Unix
        )
        .unwrap(),
        PathBuf::from("/profile/LYNX/control/connection.json")
    );
    assert_eq!(
        resolve_discovery(
            env_map(&[("XDG_CONFIG_HOME", "/xdg")]),
            home,
            Platform::Unix
        )
        .unwrap(),
        PathBuf::from("/xdg/LYNX/control/connection.json")
    );
    assert_eq!(
        resolve_discovery(
            env_map(&[("XDG_CONFIG_HOME", "relative")]),
            home,
            Platform::Unix
        )
        .unwrap(),
        PathBuf::from("/home/user/.config/LYNX/control/connection.json")
    );
    assert_eq!(
        resolve_discovery(env_map(&[]), home, Platform::Unix).unwrap(),
        PathBuf::from("/home/user/.config/LYNX/control/connection.json")
    );
    assert_eq!(
        resolve_discovery(env_map(&[]), home, Platform::MacOs).unwrap(),
        PathBuf::from("/home/user/Library/Application Support/LYNX/control/connection.json")
    );
    assert_eq!(
        resolve_discovery(
            env_map(&[("APPDATA", "/appdata")]),
            home,
            Platform::Windows
        )
        .unwrap(),
        PathBuf::from("/appdata/LYNX/control/connection.json")
    );
    assert!(resolve_discovery(env_map(&[]), home, Platform::Windows).is_err());
}

#[cfg(unix)]
#[test]
fn private_discovery_file_checks() {
    let dir = temp_dir("private");
    let path = dir.join("connection.json");
    fs::write(&path, b"{}").unwrap();
    set_mode(&path, 0o600);
    assert_eq!(private_bytes(&path).unwrap(), b"{}");

    set_mode(&path, 0o644);
    assert!(private_bytes(&path).is_err());

    set_mode(&path, 0o600);
    let link = dir.join("link.json");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(private_bytes(&link).is_err());

    let big = dir.join("big.json");
    fs::write(&big, vec![b'x'; DISCOVERY_LIMIT + 1]).unwrap();
    set_mode(&big, 0o600);
    assert!(private_bytes(&big).is_err());

    assert!(private_bytes(Path::new("relative.json")).is_err());
}

#[cfg(unix)]
#[test]
fn nofollow_fallback_compares_inodes() {
    let dir = temp_dir("same-file");
    let file = dir.join("file.json");
    fs::write(&file, b"{}").unwrap();

    let before = fs::symlink_metadata(&file).unwrap();
    let after = fs::metadata(&file).unwrap();
    assert!(same_file(&before, &after));

    let link = dir.join("link.json");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let link_metadata = fs::symlink_metadata(&link).unwrap();
    assert!(!same_file(&link_metadata, &after));
}

// ---------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------

fn write_discovery(dir: &Path, port: u16, token: &str) -> PathBuf {
    let path = dir.join("connection.json");
    let record = Value::Object(vec![
        ("protocol".into(), Value::Str(PROTOCOL.into())),
        ("host".into(), Value::Str("127.0.0.1".into())),
        ("port".into(), Value::Int(port as i64)),
        ("pid".into(), Value::Int(std::process::id() as i64)),
        ("token".into(), Value::Str(token.into())),
    ]);
    fs::write(&path, json::to_compact(&record)).unwrap();
    set_mode(&path, 0o600);
    path
}

fn read_value(reader: &mut BufReader<TcpStream>) -> Option<Value> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    json::parse(line.trim_end_matches('\n').as_bytes()).ok()
}

fn send_value(stream: &mut TcpStream, value: &Value) {
    let mut data = json::to_compact(value).into_bytes();
    data.push(b'\n');
    stream.write_all(&data).unwrap();
}

/// Perform the server half of the handshake. Returns the client nonce.
fn handshake(
    reader: &mut BufReader<TcpStream>,
    writer: &mut TcpStream,
    token: &str,
    server_nonce: &str,
    good_proof: bool,
) -> String {
    let hello = read_value(reader).unwrap();
    let nonce = hello
        .get("nonce")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    let proof = if good_proof {
        crypto::to_hex(&crypto::hmac_sha256(
            token.as_bytes(),
            format!("{PROTOCOL}\nserver\n{nonce}\n{server_nonce}").as_bytes(),
        ))
    } else {
        "00".repeat(32)
    };
    send_value(
        writer,
        &Value::Object(vec![
            ("type".into(), Value::Str("challenge".into())),
            ("protocol".into(), Value::Str(PROTOCOL.into())),
            ("nonce".into(), Value::Str(server_nonce.into())),
            ("proof".into(), Value::Str(proof)),
        ]),
    );
    if good_proof {
        let auth = read_value(reader).unwrap();
        let expected = crypto::to_hex(&crypto::hmac_sha256(
            token.as_bytes(),
            format!("{PROTOCOL}\nclient\n{nonce}\n{server_nonce}").as_bytes(),
        ));
        assert_eq!(auth.get("proof").and_then(Value::as_str), Some(expected.as_str()));
        send_value(
            writer,
            &Value::Object(vec![
                ("type".into(), Value::Str("ready".into())),
                ("protocol".into(), Value::Str(PROTOCOL.into())),
            ]),
        );
    }
    nonce
}

fn accept(listener: &TcpListener) -> (BufReader<TcpStream>, TcpStream) {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let writer = stream.try_clone().unwrap();
    (BufReader::new(stream), writer)
}

#[test]
fn fake_server_status() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = temp_dir("status");
    let token = "ab".repeat(32);
    let discovery = write_discovery(&dir, port, &token);

    let handle = thread::spawn(move || {
        let (mut reader, mut writer) = accept(&listener);
        handshake(&mut reader, &mut writer, &token, &"cd".repeat(16), true);
        let request = read_value(&mut reader).unwrap();
        assert_eq!(request.get("op").and_then(Value::as_str), Some("status"));
        send_value(
            &mut writer,
            &Value::Object(vec![
                ("ok".into(), Value::Bool(true)),
                (
                    "result".into(),
                    Value::Object(vec![("state".into(), Value::Str("ready".into()))]),
                ),
            ]),
        );
    });

    let client = Client::from_discovery(&discovery).unwrap();
    let result = client.call("status", None, false).unwrap();
    assert_eq!(result.get("state").and_then(Value::as_str), Some("ready"));
    handle.join().unwrap();
}

#[test]
fn fake_server_rejects_wrong_proof() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = temp_dir("wrong-proof");
    let token = "ab".repeat(32);
    let discovery = write_discovery(&dir, port, &token);

    let handle = thread::spawn(move || {
        let (mut reader, mut writer) = accept(&listener);
        handshake(&mut reader, &mut writer, &token, &"cd".repeat(16), false);
    });

    let client = Client::from_discovery(&discovery).unwrap();
    let error = client.call("status", None, false).unwrap_err();
    assert!(error.contains("Server proof failed"), "{error}");
    handle.join().unwrap();
}

#[test]
fn fake_server_read_pagination() {
    let document = {
        let mut text = String::from("{\"items\":[");
        for index in 0..10000 {
            if index > 0 {
                text.push(',');
            }
            text.push_str(&format!("\"item-{index:08}\""));
        }
        text.push_str("]}");
        text.into_bytes()
    };
    assert!(document.len() > 2 * 65536);
    let document_hash = crypto::to_hex(&crypto::sha256(&document));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = temp_dir("read");
    let token = "ab".repeat(32);
    let discovery = write_discovery(&dir, port, &token);

    let server_document = document.clone();
    let server_hash = document_hash.clone();
    let server_token = token.clone();
    let handle = thread::spawn(move || {
        loop {
            let (mut reader, mut writer) = accept(&listener);
            handshake(
                &mut reader,
                &mut writer,
                &server_token,
                &"cd".repeat(16),
                true,
            );
            let request = read_value(&mut reader).unwrap();
            assert_eq!(
                request.get("op").and_then(Value::as_str),
                Some("project.read")
            );
            let offset = request
                .get("args")
                .and_then(|args| args.get("offset"))
                .and_then(Value::as_i64)
                .unwrap_or(0) as usize;
            let end = (offset + 65536).min(server_document.len());
            let chunk = &server_document[offset..end];
            let mut page = vec![
                ("snapshotId".into(), Value::Str("snap-1".into())),
                ("documentHash".into(), Value::Str(server_hash.clone())),
                ("projectId".into(), Value::Str("proj-1".into())),
                ("controlEpoch".into(), Value::Int(3)),
                ("revision".into(), Value::Int(7)),
                (
                    "totalBytes".into(),
                    Value::Int(server_document.len() as i64),
                ),
                ("encoding".into(), Value::Str("base64".into())),
                ("offset".into(), Value::Int(offset as i64)),
                ("data".into(), Value::Str(base64::encode(chunk))),
            ];
            if end < server_document.len() {
                page.push(("nextOffset".into(), Value::Int(end as i64)));
            }
            send_value(
                &mut writer,
                &Value::Object(vec![
                    ("ok".into(), Value::Bool(true)),
                    ("result".into(), Value::Object(page)),
                ]),
            );
            if end >= server_document.len() {
                break;
            }
        }
    });

    let client = Client::from_discovery(&discovery).unwrap();
    let (read, metadata) = client.read_project().unwrap();
    assert_eq!(read, document);
    assert_eq!(
        metadata.get("documentHash").and_then(Value::as_str),
        Some(document_hash.as_str())
    );
    handle.join().unwrap();
}

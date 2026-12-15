//! Full-project snapshots: immutable, bounded page reads and a hash-guarded edit.
//! Port of `src/engine/RemoteProjectControl.cpp`.
//!
//! Boundary: the engine (`ProjectEngine`) and the native document codec (`ProjectDocument`)
//! are injected; the snapshot lifetime, paging, hash fencing, cancellation and staging policy
//! are here in full.

use std::collections::VecDeque;

use lynx_core::song::song::Song;

use crate::json::Json;
use crate::remote_control::{object, random_hex};
use crate::remote_document::{self, ProjectDocument, MAX_BYTES, MAX_PAGE};
use crate::remote_error::RemoteError;

pub fn is_remote_project_operation(operation: &str) -> bool {
    operation == "project.read" || operation == "project.edit"
}

/// The engine side of the project document: song, revision and one guarded transaction.
pub trait ProjectEngine {
    fn song(&self) -> &Song;
    fn song_stamp(&self) -> u64;
    fn playing(&self) -> bool;
    fn is_recording(&self) -> bool;
    /// A copy with live hosted state captured, for the exact snapshot.
    fn snapshot_for_remote_control(&self) -> Song;

    /// Run `change` on the live song and commit it as one undo step. `capture_hosted_state`
    /// asks the engine to capture hosted plugin state before staging (the C++ `true`).
    fn edit_remote_transaction(
        &mut self,
        change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>,
        cancelled: &dyn Fn() -> bool,
        capture_hosted_state: bool,
    ) -> Result<bool, RemoteError>;
}

struct Snapshot {
    id: String,
    project: String,
    document: String,
    digest: String,
    revision: u64,
}

pub struct RemoteProjectControl<C: ProjectDocument> {
    codec: C,
    snapshots: VecDeque<Snapshot>,
}

impl<C: ProjectDocument> RemoteProjectControl<C> {
    pub fn new(codec: C) -> Self {
        Self { codec, snapshots: VecDeque::new() }
    }

    pub fn dispatch<E: ProjectEngine>(
        &mut self,
        engine: &mut E,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Json, RemoteError> {
        if cancelled() {
            return Err(RemoteError::invalid("Project operation cancelled before commit"));
        }
        if engine.playing() || engine.is_recording() {
            return Err(RemoteError::new(
                "busy",
                "Stop playback and recording before full project snapshots or edits",
            ));
        }
        let revision = engine.song_stamp();
        let project = engine.song().project_id.clone();
        self.snapshots.retain(|snapshot| snapshot.revision == revision && snapshot.project == project);
        if operation == "project.read" {
            return self.read(engine, args, cancelled);
        }
        if operation != "project.edit" {
            return Err(RemoteError::invalid("Unsupported project operation"));
        }
        self.edit(engine, args, cancelled)
    }

    fn read<E: ProjectEngine>(
        &mut self,
        engine: &E,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Json, RemoteError> {
        fields(args, &["snapshotId", "expectedDocumentHash", "offset", "limit"])?;
        let offset = integer(args, "offset", 0, MAX_BYTES as i64)? as usize;
        let limit = integer(args, "limit", 0, MAX_PAGE as i64)? as usize;
        let limit = if args.get("limit").is_some() { limit } else { 32768 };
        if limit == 0 {
            return Err(RemoteError::invalid("Project page limit must be in 1..65536"));
        }
        let _ = cancelled;
        if args.get("snapshotId").is_none() {
            if offset != 0 || args.get("expectedDocumentHash").is_some() {
                return Err(RemoteError::invalid("A continuation requires its snapshotId and document hash"));
            }
            let document = remote_document::bytes(&self.codec, &engine.snapshot_for_remote_control())?;
            let mut held: usize = self.snapshots.iter().map(|snapshot| snapshot.document.len()).sum();
            while !self.snapshots.is_empty()
                && (self.snapshots.len() >= 4 || held + document.len() > MAX_BYTES)
            {
                held -= self.snapshots.front().map(|s| s.document.len()).unwrap_or(0);
                self.snapshots.pop_front();
            }
            let id = random_hex(16);
            let digest = remote_document::hash(&document);
            self.snapshots.push_back(Snapshot {
                id,
                project: engine.song().project_id.clone(),
                document,
                digest,
                revision: engine.song_stamp(),
            });
        }
        let snapshot = if args.get("snapshotId").is_some() {
            let Some(id) = args.get("snapshotId").and_then(Json::as_str) else {
                return Err(RemoteError::invalid("Page requires the exact snapshot ID and document hash"));
            };
            if !remote_auth_hex(id, 32) || args.get("expectedDocumentHash").and_then(Json::as_str).is_none() {
                return Err(RemoteError::invalid("Page requires the exact snapshot ID and document hash"));
            }
            self.snapshots.iter().find(|snapshot| snapshot.id == id)
        } else {
            self.snapshots.back()
        };
        let Some(snapshot) = snapshot else {
            return Err(RemoteError::new("changed", "Project snapshot expired, changed or has the wrong hash; start a new read"));
        };
        if args.get("snapshotId").is_some()
            && args.get("expectedDocumentHash").and_then(Json::as_str) != Some(snapshot.digest.as_str())
        {
            return Err(RemoteError::new("changed", "Project snapshot expired, changed or has the wrong hash; start a new read"));
        }
        if offset > snapshot.document.len() {
            return Err(RemoteError::invalid("Project page offset is past the document end"));
        }
        let count = limit.min(snapshot.document.len() - offset);
        let data = base64(snapshot.document.as_bytes().get(offset..offset + count).unwrap_or(&[]));
        let mut result = object([
            ("snapshotId", Json::String(snapshot.id.clone())),
            ("documentHash", Json::String(snapshot.digest.clone())),
            ("encoding", Json::String("base64".into())),
            ("data", Json::String(data)),
            ("offset", Json::Number(offset as f64)),
            ("totalBytes", Json::Number(snapshot.document.len() as f64)),
            ("revision", Json::Number(snapshot.revision as f64)),
            ("projectId", Json::String(snapshot.project.clone())),
        ]);
        if offset + count < snapshot.document.len() {
            result.set("nextOffset", Json::Number((offset + count) as f64));
        }
        Ok(result)
    }

    fn edit<E: ProjectEngine>(
        &mut self,
        engine: &mut E,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Json, RemoteError> {
        fields(
            args,
            &["snapshotId", "expectedDocumentHash", "patch", "expectedProjectId", "expectedEpoch", "expectedRevision"],
        )?;
        let id = args.get("snapshotId").and_then(Json::as_str);
        let expected = args.get("expectedDocumentHash").and_then(Json::as_str);
        if !id.is_some_and(|id| remote_auth_hex(id, 32)) || !expected.is_some_and(|hash| remote_auth_hex(hash, 64)) {
            return Err(RemoteError::invalid("Project edit requires its snapshot ID and SHA-256 document hash"));
        }
        let found = self
            .snapshots
            .iter()
            .find(|snapshot| Some(snapshot.id.as_str()) == id && Some(snapshot.digest.as_str()) == expected)
            .map(|snapshot| snapshot.digest.clone());
        let Some(digest) = found else {
            return Err(RemoteError::new("changed", "Project snapshot expired or changed; read before planning another edit"));
        };
        let patch = args.get("patch").cloned().unwrap_or(Json::Null);
        let operation_count = patch.as_array().map(|a| a.len()).unwrap_or(0);
        let mut stage_error = None;
        let changed = engine.edit_remote_transaction(
            &mut |current| {
                if cancelled() {
                    return Err(RemoteError::invalid("Project operation cancelled before commit"));
                }
                if remote_document::hash(&remote_document::bytes(&self.codec, current)?) != digest {
                    return Err(RemoteError::new("changed", "Project or live plugin state changed after the snapshot; nothing was committed"));
                }
                let staged = match remote_document::stage(&self.codec, current, &patch) {
                    Ok(staged) => staged,
                    Err(error) => {
                        stage_error = Some(error.clone());
                        return Err(error);
                    }
                };
                if cancelled() {
                    return Err(RemoteError::invalid("Project operation cancelled before commit"));
                }
                *current = staged;
                Ok(())
            },
            cancelled,
            true,
        )?;
        if let Some(error) = stage_error {
            return Err(error);
        }
        if changed {
            self.snapshots.clear();
        }
        let mut after_hash = digest;
        if changed {
            match remote_document::bytes(&self.codec, &engine.snapshot_for_remote_control()) {
                Ok(document) => after_hash = remote_document::hash(&document),
                Err(_) => {
                    return Err(RemoteError::uncertain(
                        "uncertain",
                        "Project edit committed, but its final document could not be inspected; read before retrying",
                    ))
                }
            }
        }
        Ok(object([
            ("changed", Json::Bool(changed)),
            ("operationCount", Json::Number(operation_count as f64)),
            ("documentHash", Json::String(after_hash)),
        ]))
    }
}

fn remote_auth_hex(value: &str, size: usize) -> bool {
    value.len() == size && value.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), RemoteError> {
    let Some(values) = args.as_object() else {
        return Err(RemoteError::invalid("Project API arguments must be an object"));
    };
    for (name, _) in values {
        if !allowed.contains(&name.as_str()) {
            return Err(RemoteError::invalid("Unknown project API argument"));
        }
    }
    Ok(())
}

fn integer(args: &Json, key: &str, low: i64, high: i64) -> Result<i64, RemoteError> {
    let Some(value) = args.get(key) else {
        return Ok(0);
    };
    let n = value
        .as_f64()
        .ok_or_else(|| RemoteError::invalid("Project page offset/limit must be integers"))?;
    if !n.is_finite() || n.floor() != n || n < low as f64 || n > high as f64 {
        return Err(RemoteError::invalid("Project page offset/limit is out of range"));
    }
    Ok(n as i64)
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let value = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[(value >> 18) as usize & 63] as char);
        out.push(TABLE[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(value >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[value as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    struct Codec;
    impl ProjectDocument for Codec {
        fn to_json(&self, song: &Song) -> Result<String, String> {
            Ok(Json::Object(vec![
                ("format".into(), Json::String("test".into())),
                ("version".into(), Json::Number(1.0)),
                ("projectId".into(), Json::String(song.project_id.clone())),
                ("nextUid".into(), Json::Number(song.next_uid as f64)),
                ("session".into(), Json::Object(Vec::new())),
                ("bpm".into(), Json::Number(song.bpm)),
                ("patterns".into(), Json::Array(song.patterns.iter().map(|p| Json::Object(vec![("name".into(), Json::String(p.name.clone()))])).collect())),
            ]).to_text())
        }
        fn from_json(&self, text: &str) -> Result<Song, String> {
            let value = Json::from_text(text)?;
            let mut song = Song::default();
            song.project_id = value.get("projectId").and_then(Json::as_str).unwrap_or("").into();
            song.next_uid = value.get("nextUid").and_then(Json::as_f64).unwrap_or(0.0) as u64;
            song.bpm = value.get("bpm").and_then(Json::as_f64).unwrap_or(120.0);
            if let Some(patterns) = value.get("patterns").and_then(Json::as_array) {
                song.patterns = patterns
                    .iter()
                    .map(|p| lynx_core::song::pattern::Pattern {
                        name: p.get("name").and_then(Json::as_str).unwrap_or("").into(),
                        ..Default::default()
                    })
                    .collect();
            }
            Ok(song)
        }
    }

    struct Engine {
        song: Song,
        stamp: u64,
        playing: bool,
    }
    impl ProjectEngine for Engine {
        fn song(&self) -> &Song { &self.song }
        fn song_stamp(&self) -> u64 { self.stamp }
        fn playing(&self) -> bool { self.playing }
        fn is_recording(&self) -> bool { false }
        fn snapshot_for_remote_control(&self) -> Song { self.song.clone() }
        fn edit_remote_transaction(
            &mut self,
            change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>,
            _cancelled: &dyn Fn() -> bool,
            _capture: bool,
        ) -> Result<bool, RemoteError> {
            let mut next = self.song.clone();
            change(&mut next)?;
            self.song = next;
            self.stamp += 1;
            Ok(true)
        }
    }

    fn engine() -> Engine {
        let mut song = Song::default();
        song.project_id = "project".into();
        song.bpm = 120.0;
        song.patterns = vec![lynx_core::song::pattern::Pattern { name: "A".into(), ..Default::default() }];
        Engine { song, stamp: 3, playing: false }
    }

    fn args(text: &str) -> Json {
        Json::from_text(text).unwrap()
    }

    // tests/RemoteProjectControlTests.cpp: paging and hash fencing (with a toy native codec)
    #[test]
    fn paging_and_edit() {
        let mut engine = engine();
        let mut control = RemoteProjectControl::new(Codec);
        let first = control
            .dispatch(&mut engine, "project.read", &args(r#"{"offset":0,"limit":48}"#), &|| false)
            .unwrap();
        let id = first.get("snapshotId").and_then(Json::as_str).unwrap().to_owned();
        let hash = first.get("documentHash").and_then(Json::as_str).unwrap().to_owned();
        let total = first.get("totalBytes").and_then(Json::as_f64).unwrap() as usize;
        assert_eq!(id.len(), 32);
        assert_eq!(hash.len(), 64);
        assert_eq!(first.get("encoding").and_then(Json::as_str), Some("base64"));
        assert!(total > 48);
        assert_eq!(first.get("nextOffset").and_then(Json::as_f64), Some(48.0));

        let second = control
            .dispatch(
                &mut engine,
                "project.read",
                &args(&format!(r#"{{"snapshotId":"{id}","expectedDocumentHash":"{hash}","offset":48,"limit":48}}"#)),
                &|| false,
            )
            .unwrap();
        assert_eq!(second.get("offset").and_then(Json::as_f64), Some(48.0));
        assert_eq!(second.get("totalBytes").and_then(Json::as_f64), Some(total as f64));

        let wrong = control.dispatch(
            &mut engine,
            "project.read",
            &args(&format!(r#"{{"snapshotId":"{id}","expectedDocumentHash":"{}","offset":0,"limit":8}}"#, "0".repeat(64))),
            &|| false,
        );
        assert_eq!(wrong.unwrap_err().code, "changed");

        let edit = control.dispatch(
            &mut engine,
            "project.edit",
            &args(&format!(
                r#"{{"snapshotId":"{id}","expectedDocumentHash":"{hash}","patch":[{{"op":"replace","path":"/bpm","value":130}}]}}"#
            )),
            &|| false,
        ).unwrap();
        assert_eq!(edit.get("changed").and_then(Json::as_bool), Some(true));
        assert_eq!(edit.get("operationCount").and_then(Json::as_f64), Some(1.0));
        assert_eq!(engine.song.bpm, 130.0);
        assert_eq!(engine.stamp, 4);

        // the old snapshot is gone after a committed edit
        let stale = control.dispatch(
            &mut engine,
            "project.read",
            &args(&format!(r#"{{"snapshotId":"{id}","expectedDocumentHash":"{hash}","offset":0,"limit":8}}"#)),
            &|| false,
        );
        assert_eq!(stale.unwrap_err().code, "changed");
    }

    // RemoteProjectControl.cpp: at most four snapshots are held; an evicted one is
    // "changed", continuations need their exact hash, and pages stay bounded.
    #[test]
    fn snapshot_ring_is_bounded_and_continuations_are_fenced() {
        let mut engine = engine();
        let mut control = RemoteProjectControl::new(Codec);
        let mut held = Vec::new();
        for _ in 0..5 {
            let read = control
                .dispatch(&mut engine, "project.read", &args(r#"{"offset":0,"limit":8}"#), &|| false)
                .unwrap();
            held.push((
                read.get("snapshotId").and_then(Json::as_str).unwrap().to_owned(),
                read.get("documentHash").and_then(Json::as_str).unwrap().to_owned(),
            ));
        }
        let stale = control.dispatch(
            &mut engine,
            "project.read",
            &args(&format!(
                r#"{{"snapshotId":"{}","expectedDocumentHash":"{}","offset":0,"limit":8}}"#,
                held[0].0, held[0].1
            )),
            &|| false,
        );
        assert_eq!(stale.unwrap_err().code, "changed");
        let live = control.dispatch(
            &mut engine,
            "project.read",
            &args(&format!(
                r#"{{"snapshotId":"{}","expectedDocumentHash":"{}","offset":0,"limit":8}}"#,
                held[4].0, held[4].1
            )),
            &|| false,
        );
        assert!(live.is_ok());
        let wrong_hash = control.dispatch(
            &mut engine,
            "project.read",
            &args(&format!(
                r#"{{"snapshotId":"{}","expectedDocumentHash":"{}","offset":0,"limit":8}}"#,
                held[4].0,
                "0".repeat(64)
            )),
            &|| false,
        );
        assert_eq!(wrong_hash.unwrap_err().code, "changed");
        for bad in [
            r#"{"limit":0}"#.to_owned(),
            r#"{"offset":100000}"#.to_owned(),
            r#"{"offset":1}"#.to_owned(),
            r#"{"future":1}"#.to_owned(),
            format!(r#"{{"snapshotId":"{}","offset":0,"limit":8}}"#, held[4].0),
        ] {
            assert!(control.dispatch(&mut engine, "project.read", &args(&bad), &|| false).is_err(), "{bad}");
        }
        assert!(control.dispatch(&mut engine, "project.read", &args("{}"), &|| true).is_err());
    }

    #[test]
    fn busy_and_cancelled() {
        let mut engine = engine();
        engine.playing = true;
        let mut control = RemoteProjectControl::new(Codec);
        assert_eq!(
            control.dispatch(&mut engine, "project.read", &args("{}"), &|| false).unwrap_err().code,
            "busy"
        );
        engine.playing = false;
        assert_eq!(
            control.dispatch(&mut engine, "project.read", &args("{}"), &|| true).unwrap_err().code,
            "invalid"
        );
    }
}

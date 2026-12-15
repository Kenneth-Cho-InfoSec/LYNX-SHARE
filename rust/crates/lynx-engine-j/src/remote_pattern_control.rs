//! Remote Pattern operations: parse `pattern.create` / `pattern.clone` / `pattern.set`,
//! validate, stage and commit through the control host. Port of `RemotePatternControl.cpp`.

use crate::json::Json;
use crate::remote_control::ControlHost;
use crate::remote_error::RemoteError;
use crate::remote_pattern_edits as edits;

pub fn is_remote_pattern_operation(operation: &str) -> bool {
    matches!(operation, "pattern.create" | "pattern.clone" | "pattern.set")
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), RemoteError> {
    let Some(values) = args.as_object() else {
        return Err(RemoteError::invalid("Expected an object"));
    };
    for (name, _) in values {
        if !allowed.contains(&name.as_str()) {
            return Err(RemoteError::invalid(format!("Unknown field: {name}")));
        }
    }
    Ok(())
}

fn integer(args: &Json, key: &str, low: i64, high: i64) -> Result<i64, RemoteError> {
    let value = args.get(key).ok_or_else(|| RemoteError::invalid(format!("{key} must be an integer")))?;
    let n = value.as_f64().ok_or_else(|| RemoteError::invalid(format!("{key} must be an integer")))?;
    if !n.is_finite() || n.floor() != n || n < low as f64 || n > high as f64 {
        return Err(RemoteError::invalid(format!("{key} is out of range")));
    }
    Ok(n as i64)
}

fn name(args: &Json) -> Result<Option<String>, RemoteError> {
    let Some(value) = args.get("name") else { return Ok(None) };
    let Some(text) = value.as_str() else {
        return Err(RemoteError::invalid("name must be a string"));
    };
    if text.trim().is_empty() || text.chars().count() > 256 {
        return Err(RemoteError::invalid("name must contain visible text and be at most 256 characters"));
    }
    if text.chars().any(|c| (c as u32) < 32 || (127..=159).contains(&(c as u32))) {
        return Err(RemoteError::invalid("name must not contain control characters"));
    }
    Ok(Some(text.to_owned()))
}

pub fn dispatch_remote_pattern<H: ControlHost>(
    host: &mut H,
    operation: &str,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    if !is_remote_pattern_operation(operation) {
        return Err(RemoteError::invalid("Unsupported pattern operation"));
    }
    if host.playing() || host.is_recording() {
        return Err(RemoteError::invalid("Stop playback and recording before editing patterns"));
    }
    if operation == "pattern.clone" {
        fields(args, &["index", "name", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    } else {
        fields(args, &["index", "name", "lengthTicks", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    }
    let create = operation == "pattern.create";
    let clone = operation == "pattern.clone";
    let count = host.song().patterns.len() as i64;
    let index = if create && args.get("index").is_none() {
        count as i32
    } else {
        integer(args, "index", 0, if create { count } else { count - 1 })? as i32
    };
    let next_name = name(args)?;
    let length = if args.get("lengthTicks").is_some() {
        Some(integer(args, "lengthTicks", 0, edits::MAX_LENGTH)?)
    } else {
        None
    };
    let mut changed = true;
    if create {
        edits::validate_create(host.song(), index, next_name.as_deref(), length.unwrap_or(0)).map_err(RemoteError::invalid)?;
    } else if clone {
        edits::validate_clone(host.song(), index, next_name.as_deref()).map_err(RemoteError::invalid)?;
    } else {
        changed = edits::metadata_changed(host.song(), index, next_name.as_deref(), length).map_err(RemoteError::invalid)?;
    }
    if cancelled() {
        return Err(RemoteError::invalid("Pattern operation cancelled before committing changes"));
    }
    // A no-op must not capture hosted state, add an undo step or advance the revision.
    let mut result_index = index;
    if changed {
        let mut staged = None;
        changed = host
            .edit_song(
                &mut |song| {
                    let result = if create {
                        edits::create(song, Some(index), next_name.as_deref(), length.unwrap_or(0))
                    } else if clone {
                        edits::clone(song, index, next_name.as_deref())
                    } else {
                        edits::set(song, index, next_name.as_deref(), length)
                    }
                    .map_err(RemoteError::invalid)?;
                    result_index = result.index;
                    *song = result.song;
                    staged = Some(());
                    Ok(())
                },
                cancelled,
            )
            .map_err(|error| {
                if error.uncertain {
                    error
                } else {
                    error
                }
            })?;
        let _ = staged;
    }
    let song = host.song();
    let pattern = song
        .patterns
        .get(result_index as usize)
        .ok_or_else(|| RemoteError::uncertain("uncertain", "The pattern edit ran but its response could not be built; inspect before retrying"))?;
    Ok(crate::remote_control::object([
        ("index", Json::Number(result_index as f64)),
        ("patternId", Json::String(lynx_core::song::session_ids::to_hex(pattern.uid))),
        ("name", Json::String(pattern.name.clone())),
        ("lengthTicks", Json::Number(pattern.set_length() as f64)),
        ("effectiveLengthTicks", Json::Number(pattern.effective_length(song.meter()) as f64)),
        ("patternCount", Json::Number(song.patterns.len() as f64)),
        ("changed", Json::Bool(changed)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestHost;

    #[test]
    fn create_parses_and_commits() {
        let mut host = TestHost::new();
        let args = Json::from_text(
            r#"{"index":0,"name":"New","expectedProjectId":"project","expectedRevision":9,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        let result = dispatch_remote_pattern(&mut host, "pattern.create", &args, &|| false).unwrap();
        assert_eq!(result.get("index").and_then(Json::as_f64), Some(0.0));
        assert_eq!(result.get("changed").and_then(Json::as_bool), Some(true));
        assert_eq!(host.song.patterns.len(), 2);
        assert_eq!(host.song.patterns[0].name, "New");
        assert_eq!(host.stamp, 10);

        let unknown = Json::from_text(
            r#"{"index":0,"future":1,"expectedProjectId":"project","expectedRevision":10,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        assert_eq!(
            dispatch_remote_pattern(&mut host, "pattern.create", &unknown, &|| false).unwrap_err().code,
            "invalid"
        );
    }

    // RemotePatternControl.cpp: a no-op set does not commit, clone stages a copy, and the
    // parser rejects malformed names, lengths and indices before the commit fence.
    #[test]
    fn set_noop_clone_and_parser_rejects() {
        let mut host = TestHost::new();
        let length = host.song.patterns[0].set_length();
        let stamp = host.stamp;
        let noop = host.guarded(
            "pattern.set",
            &format!(r#"{{"args":{{"index":0,"name":"Lead","lengthTicks":{length}}}}}"#),
        );
        let result = dispatch_remote_pattern(&mut host, "pattern.set", &noop, &|| false).unwrap();
        assert_eq!(result.get("changed").and_then(Json::as_bool), Some(false));
        assert_eq!(host.stamp, stamp);

        let clone = host.guarded("pattern.clone", r#"{"args":{"index":0,"name":"Copy"}}"#);
        let result = dispatch_remote_pattern(&mut host, "pattern.clone", &clone, &|| false).unwrap();
        assert_eq!(result.get("changed").and_then(Json::as_bool), Some(true));
        assert_eq!(host.song.patterns.len(), 2);
        assert_eq!(host.song.patterns[1].name, "Copy");

        for bad in [
            r#"{"index":3,"name":"X"}"#.to_owned(),
            r#"{"index":0,"name":"   "}"#.to_owned(),
            format!(r#"{{"index":0,"name":"{}"}}"#, "x".repeat(257)),
            r#"{"index":0,"name":"bad\u0001"}"#.to_owned(),
            r#"{"index":0,"name":5}"#.to_owned(),
            r#"{"index":0,"lengthTicks":-1}"#.to_owned(),
            r#"{"index":0,"lengthTicks":1.5}"#.to_owned(),
            r#"{"index":0,"future":1}"#.to_owned(),
        ] {
            let args = host.guarded("pattern.set", &format!(r#"{{"args":{bad}}}"#));
            assert!(dispatch_remote_pattern(&mut host, "pattern.set", &args, &|| false).is_err(), "{bad}");
        }
        let cancelled = host.guarded("pattern.set", r#"{"args":{"index":0,"name":"Other"}}"#);
        assert!(dispatch_remote_pattern(&mut host, "pattern.set", &cancelled, &|| true).is_err());
        host.playing = true;
        assert!(dispatch_remote_pattern(&mut host, "pattern.set", &cancelled, &|| false).is_err());
    }
}

//! Remote instrument operations: the generator catalog and staged channel
//! creation/replacement. Port of `RemoteInstrumentControl.cpp`.
//!
//! Boundary: `InstrumentHost` supplies the catalog entries and the hosted-plugin
//! preparation/discard; the request parsing, validation, commit fences and staging are here.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

use crate::json::Json;
use crate::remote_control::{object, ControlHost};
use crate::remote_error::RemoteError;
use crate::remote_instrument_edits as edits;

/// One catalog entry: the C++ `generators::Entry`.
#[derive(Clone, Debug)]
pub struct CatalogEntry {
    pub key: String,
    pub label: String,
    pub manufacturer: String,
    pub format: String,
    pub kind: InstrumentKind,
    pub available: bool,
    pub unavailable_reason: String,
    /// The prepared generator the catalog would make.
    pub generator: ChannelDef,
}

pub trait InstrumentHost: ControlHost {
    fn catalog(&self) -> Vec<CatalogEntry>;
    fn sample_rate(&self) -> f64;
    /// Prepare the hosted plugin of `generator` (no project change on failure).
    fn preload_checked(&mut self, generator: &ChannelDef, rate: f64) -> Result<(), String>;
    /// Discard a prepared hosted plugin.
    fn discard_preloaded(&mut self, generator: &ChannelDef, rate: f64);
}

pub fn is_remote_instrument_operation(operation: &str) -> bool {
    matches!(operation, "instrument.catalog" | "channel.create" | "instrument.replace")
}

fn invalid<T>(message: impl Into<String>) -> Result<T, RemoteError> {
    Err(RemoteError::invalid(message))
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), RemoteError> {
    let Some(values) = args.as_object() else {
        return invalid("Expected an object");
    };
    for (name, _) in values {
        if !allowed.contains(&name.as_str()) {
            return invalid(format!("Unknown field: {name}"));
        }
    }
    Ok(())
}

fn string(args: &Json, key: &str, low: usize, high: usize) -> Result<String, RemoteError> {
    let Some(text) = args.get(key).and_then(Json::as_str) else {
        return invalid(format!("{key} must be a string"));
    };
    if text.chars().count() < low || text.chars().count() > high {
        return invalid(format!("{key} has an invalid length"));
    }
    if text.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
        return invalid(format!("{key} must not contain control characters"));
    }
    Ok(text.to_owned())
}

fn integer(args: &Json, key: &str, low: i64, high: i64) -> Result<i64, RemoteError> {
    let Some(value) = args.get(key) else {
        return invalid(format!("{key} must be an integer"));
    };
    let Some(n) = value.as_f64() else {
        return invalid(format!("{key} must be an integer"));
    };
    if !n.is_finite() || n.floor() != n || n < low as f64 || n > high as f64 {
        return invalid(format!("{key} is out of range"));
    }
    Ok(n as i64)
}

fn instrument_id(entry: &CatalogEntry) -> String {
    if entry.kind == InstrumentKind::Plugin {
        format!("plugin:{}", entry.key)
    } else {
        entry.key.clone()
    }
}

fn check_commit<H: InstrumentHost>(
    host: &H,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    if cancelled() {
        return invalid("Instrument operation cancelled before committing changes");
    }
    let revision = args.get("expectedRevision").and_then(Json::as_f64);
    if args.get("expectedProjectId").and_then(Json::as_str) != Some(host.song().project_id.as_str())
        || !revision.is_some_and(|r| r >= 0.0 && r.fract() == 0.0 && r as u64 == host.song_stamp())
    {
        return invalid("The project changed while preparing the instrument; inspect it again");
    }
    if host.playing() || host.is_recording() {
        return invalid("Stop playback and recording before editing instruments");
    }
    Ok(())
}

fn catalog<H: InstrumentHost>(host: &H, args: &Json) -> Result<Json, RemoteError> {
    fields(args, &["query", "offset", "limit"])?;
    let query = if args.get("query").is_some() { string(args, "query", 0, 256)? } else { String::new() };
    let offset = if args.get("offset").is_some() { integer(args, "offset", 0, 100_000)? as usize } else { 0 };
    let limit = if args.get("limit").is_some() { integer(args, "limit", 1, 512)? as usize } else { 256 };
    let all: Vec<Json> = host
        .catalog()
        .into_iter()
        .filter(|entry| {
            let needle = query.to_ascii_lowercase();
            query.is_empty()
                || entry.label.to_ascii_lowercase().contains(&needle)
                || entry.manufacturer.to_ascii_lowercase().contains(&needle)
        })
        .map(|entry| {
            let mut value = object([
                ("instrumentId", Json::String(instrument_id(&entry))),
                ("name", Json::String(entry.label.clone())),
                ("type", Json::String(if entry.kind == InstrumentKind::Plugin { "hosted" } else { "native" }.into())),
                ("available", Json::Bool(entry.available)),
            ]);
            if !entry.unavailable_reason.is_empty() {
                value.set("reason", Json::String(entry.unavailable_reason.clone()));
            }
            if !entry.format.is_empty() {
                value.set("format", Json::String(entry.format.clone()));
            }
            if !entry.manufacturer.is_empty() {
                value.set("manufacturer", Json::String(entry.manufacturer.clone()));
            }
            value
        })
        .collect();
    let selected: Vec<Json> = all.iter().skip(offset).take(limit).cloned().collect();
    let mut result = object([
        ("instruments", Json::Array(selected)),
        ("count", Json::Number(all.len() as f64)),
        ("offset", Json::Number(offset as f64)),
    ]);
    if offset + limit < all.len() {
        result.set("nextOffset", Json::Number((offset + limit) as f64));
    }
    Ok(result)
}

fn edit<H: InstrumentHost>(
    host: &mut H,
    operation: &str,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    let replace = operation == "instrument.replace";
    if replace {
        fields(args, &["instrumentId", "channelIndex", "name", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    } else {
        fields(args, &["instrumentId", "channelIndex", "mixerIndex", "name", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    }
    let id = string(args, "instrumentId", 1, 4096)?;
    let count = host.song().channels.size() as i64;
    if !replace && count >= 100_000 {
        return invalid("The Channel Rack has reached the control channel limit");
    }
    let at = if replace || args.get("channelIndex").is_some() {
        integer(args, "channelIndex", 0, if replace { count - 1 } else { count })? as i32
    } else {
        count as i32
    };
    let mixer = if args.get("mixerIndex").is_some() {
        Some(integer(args, "mixerIndex", 0, host.song().mixer.size() as i64 - 1)? as i32)
    } else {
        None
    };
    let name = if args.get("name").is_some() { Some(string(args, "name", 1, 256)?) } else { None };
    let Some(entry) = host.catalog().into_iter().find(|entry| instrument_id(entry) == id) else {
        return invalid("Unknown instrumentId; choose an instrument returned by instrument.catalog");
    };
    if !entry.available {
        return invalid(format!("The selected instrument is unavailable: {}", entry.unavailable_reason));
    }
    check_commit(host, args, cancelled)?;
    let mut generator = entry.generator;
    if let Some(name) = name {
        generator.name = name;
    }
    let hosted = generator.instrument == InstrumentKind::Plugin;
    let rate = host.sample_rate();
    if hosted {
        if let Err(error) = host.preload_checked(&generator, rate) {
            return invalid(format!("Cannot load the selected instrument: {}", error.chars().take(512).collect::<String>()));
        }
    }
    let commit = check_commit(host, args, cancelled);
    if commit.is_err() || (hosted && host.sample_rate() != rate) {
        if hosted {
            host.discard_preloaded(&generator, rate);
        }
        commit?;
        return invalid("The audio device changed while preparing the instrument; inspect it again");
    }
    let result = if replace {
        edits::replace(host.song(), at, generator.clone()).map_err(RemoteError::invalid)?
    } else {
        edits::create(host.song(), generator.clone(), Some(at), mixer).map_err(RemoteError::invalid)?
    };
    let mut staged = Some(result.song);
    host.edit_song(
        &mut |song| {
            *song = staged.take().expect("staged once");
            Ok(())
        },
        cancelled,
    )?;
    let channel = &host.song().channels[at as usize];
    Ok(object([
        ("channelIndex", Json::Number(at as f64)),
        ("instrumentId", Json::String(id)),
        ("mixerIndex", Json::Number(channel.mixer_track as f64)),
        ("name", Json::String(channel.name.clone())),
        ("channelCount", Json::Number(host.song().channels.size() as f64)),
    ]))
}

pub fn dispatch_remote_instrument<H: InstrumentHost>(
    host: &mut H,
    operation: &str,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    if operation == "instrument.catalog" {
        return catalog(host, args);
    }
    if host.playing() || host.is_recording() {
        return invalid("Stop playback and recording before editing instruments");
    }
    if operation == "channel.create" || operation == "instrument.replace" {
        return edit(host, operation, args, cancelled);
    }
    invalid("Unsupported instrument operation")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestHost;

    #[test]
    fn catalog_and_create() {
        let mut host = TestHost::new();
        let catalog_result = dispatch_remote_instrument(&mut host, "instrument.catalog", &Json::Object(Vec::new()), &|| false).unwrap();
        assert_eq!(catalog_result.get("count").and_then(Json::as_f64), Some(2.0));
        let filtered = Json::from_text(r#"{"query":"snare"}"#).unwrap();
        let filtered = dispatch_remote_instrument(&mut host, "instrument.catalog", &filtered, &|| false).unwrap();
        assert_eq!(filtered.get("count").and_then(Json::as_f64), Some(1.0));

        let args = Json::from_text(
            r#"{"instrumentId":"snare","channelIndex":1,"expectedProjectId":"project","expectedRevision":9,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        let result = dispatch_remote_instrument(&mut host, "channel.create", &args, &|| false).unwrap();
        assert_eq!(result.get("channelIndex").and_then(Json::as_f64), Some(1.0));
        assert_eq!(host.song.channels.size(), 2);
        assert_eq!(host.song.channels[1].instrument, InstrumentKind::Snare);

        let unavailable = Json::from_text(
            r#"{"instrumentId":"gone","expectedProjectId":"project","expectedRevision":10,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        assert!(dispatch_remote_instrument(&mut host, "channel.create", &unavailable, &|| false).is_err());
    }

    // RemoteInstrumentControl.cpp: catalog paging and the replace path's parsing and
    // commit fences.
    #[test]
    fn replace_catalog_paging_and_fences() {
        let mut host = TestHost::new();
        let page = dispatch_remote_instrument(
            &mut host,
            "instrument.catalog",
            &Json::from_text(r#"{"offset":0,"limit":1}"#).unwrap(),
            &|| false,
        )
        .unwrap();
        assert_eq!(page.get("count").and_then(Json::as_f64), Some(2.0));
        assert_eq!(page.get("instruments").and_then(Json::as_array).map(|a| a.len()), Some(1));
        assert_eq!(page.get("nextOffset").and_then(Json::as_f64), Some(1.0));
        for bad in [r#"{"limit":0}"#, r#"{"limit":513}"#, r#"{"offset":1.5}"#, r#"{"future":1}"#, r#"{"query":"\u0001"}"#] {
            assert!(dispatch_remote_instrument(&mut host, "instrument.catalog", &Json::from_text(bad).unwrap(), &|| false).is_err());
        }

        let replace = host.guarded(
            "instrument.replace",
            r#"{"args":{"instrumentId":"snare","channelIndex":0,"name":"Renamed"}}"#,
        );
        let result = dispatch_remote_instrument(&mut host, "instrument.replace", &replace, &|| false).unwrap();
        assert_eq!(result.get("channelIndex").and_then(Json::as_f64), Some(0.0));
        assert_eq!(result.get("name").and_then(Json::as_str), Some("Renamed"));
        assert_eq!(host.song.channels[0].instrument, InstrumentKind::Snare);
        assert_eq!(host.song.channels.size(), 1);

        let out_of_range = host.guarded(
            "instrument.replace",
            r#"{"args":{"instrumentId":"snare","channelIndex":5}}"#,
        );
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &out_of_range, &|| false).is_err());
        let unknown = host.guarded("instrument.replace", r#"{"args":{"instrumentId":"future","channelIndex":0}}"#);
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &unknown, &|| false).is_err());
        let empty_name = host.guarded("instrument.replace", r#"{"args":{"instrumentId":"snare","channelIndex":0,"name":""}}"#);
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &empty_name, &|| false).is_err());
        let mixer_field = host.guarded(
            "instrument.replace",
            r#"{"args":{"instrumentId":"snare","channelIndex":0,"mixerIndex":0}}"#,
        );
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &mixer_field, &|| false).is_err());
        let stale = Json::from_text(
            r#"{"instrumentId":"snare","channelIndex":0,"expectedProjectId":"project","expectedRevision":1,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &stale, &|| false).is_err());
        // C++ checkCommit requires an integer expectedRevision (isInt/isInt64):
        // a fractional revision truncating to the stamp still refuses.
        let mut fractional = host.guarded("instrument.replace", r#"{"args":{"instrumentId":"snare","channelIndex":0}}"#);
        fractional.set("expectedRevision", Json::Number(host.stamp as f64 + 0.5));
        let err = dispatch_remote_instrument(&mut host, "instrument.replace", &fractional, &|| false).unwrap_err();
        assert!(err.message.contains("project changed while preparing"), "{err}");
        let cancelled = host.guarded("instrument.replace", r#"{"args":{"instrumentId":"snare","channelIndex":0}}"#);
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &cancelled, &|| true).is_err());
        host.playing = true;
        assert!(dispatch_remote_instrument(&mut host, "instrument.replace", &cancelled, &|| false).is_err());
    }
}

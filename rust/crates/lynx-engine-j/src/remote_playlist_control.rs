//! Remote Playlist operations: bounded inspection and the add/update/duplicate/remove
//! transaction. Port of `RemotePlaylistControl.cpp`.

use crate::json::Json;
use crate::remote_control::{object, ControlHost};
use crate::remote_error::RemoteError;
use crate::remote_playlist_edits::{self as playlist, Action, Edit, Patch};

pub fn is_remote_playlist_operation(op: &str) -> bool {
    matches!(op, "playlist.inspect" | "playlist.edit")
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), RemoteError> {
    let Some(values) = args.as_object() else {
        return Err(RemoteError::invalid("Playlist arguments must be an object"));
    };
    for (name, _) in values {
        if !allowed.contains(&name.as_str()) {
            return Err(RemoteError::invalid(format!("Unsupported Playlist field: {name}")));
        }
    }
    Ok(())
}

fn number(args: &Json, key: &str, low: f64, high: f64) -> Result<f64, RemoteError> {
    let value = args.get(key).ok_or_else(|| RemoteError::invalid(format!("{key} must be a number")))?;
    let n = value.as_f64().ok_or_else(|| RemoteError::invalid(format!("{key} must be a number")))?;
    if !n.is_finite() || n < low || n > high {
        return Err(RemoteError::invalid(format!("{key} is outside its allowed range")));
    }
    Ok(n)
}

fn integer(args: &Json, key: &str, low: i64, high: i64) -> Result<i64, RemoteError> {
    let value = number(args, key, low as f64, high as f64)?;
    if value.floor() != value {
        return Err(RemoteError::invalid(format!("{key} must be an integer")));
    }
    Ok(value as i64)
}

fn boolean(args: &Json, key: &str) -> Result<bool, RemoteError> {
    args.get(key)
        .and_then(Json::as_bool)
        .ok_or_else(|| RemoteError::invalid(format!("{key} must be true or false")))
}

fn string(args: &Json, key: &str) -> Result<String, RemoteError> {
    args.get(key)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RemoteError::invalid(format!("{key} must be a string")))
}

fn clip_identity(edit: &Json) -> Result<u64, RemoteError> {
    let value = string(edit, "clipId")?;
    if value.len() != 16 {
        return Err(RemoteError::invalid("clipId must be 16 hexadecimal digits"));
    }
    let id = lynx_core::song::session_ids::from_hex(&value);
    if id == 0 {
        return Err(RemoteError::invalid("clipId must be a nonzero Playlist clip identity"));
    }
    Ok(id)
}

fn kind_name(kind: lynx_core::song::clip::ClipKind) -> &'static str {
    use lynx_core::song::clip::ClipKind;
    match kind {
        ClipKind::Pattern => "pattern",
        ClipKind::Audio => "audio",
        ClipKind::Automation => "automation",
    }
}

fn clip_value(clip: &lynx_core::song::clip::Clip, index: i32) -> Json {
    object([
        ("index", Json::Number(index as f64)),
        ("clipId", Json::String(lynx_core::song::session_ids::to_hex(clip.uid))),
        ("kind", Json::String(kind_name(clip.kind).into())),
        ("pattern", Json::Number(clip.pattern as f64)),
        ("channel", Json::Number(clip.channel as f64)),
        ("automation", Json::Number(clip.automation as f64)),
        ("track", Json::Number(clip.track as f64)),
        ("start", Json::Number(clip.start as f64)),
        ("length", Json::Number(clip.length as f64)),
        ("offset", Json::Number(clip.offset as f64)),
        ("offsetFraction", Json::Number(clip.offset_fraction as f64)),
        ("fadeIn", Json::Number(clip.fade_in as f64)),
        ("fadeOut", Json::Number(clip.fade_out as f64)),
        ("gain", Json::Number(clip.gain as f64)),
        ("pan", Json::Number(clip.pan as f64)),
        ("muted", Json::Bool(clip.muted)),
        ("pitch", Json::Number(clip.pitch as f64)),
        ("reversed", Json::Bool(clip.reversed)),
        ("stretch", Json::Number(clip.stretch)),
        ("crossfadeIn", Json::Number(clip.crossfade_in as f64)),
        ("crossfadeOut", Json::Number(clip.crossfade_out as f64)),
    ])
}

fn parse_patch(value: &Json) -> Result<Patch, RemoteError> {
    let mut patch = Patch::default();
    let max = playlist::MAX_TICK;
    if value.get("track").is_some() {
        patch.track = Some(integer(value, "track", 0, playlist::MAX_TRACK as i64)? as i32);
    }
    if value.get("start").is_some() {
        patch.start = Some(integer(value, "start", 0, max)?);
    }
    if value.get("length").is_some() {
        patch.length = Some(integer(value, "length", 1, max)?);
    }
    if value.get("offset").is_some() {
        patch.offset = Some(integer(value, "offset", 0, max)?);
    }
    if value.get("fadeIn").is_some() {
        patch.fade_in = Some(integer(value, "fadeIn", 0, max)?);
    }
    if value.get("fadeOut").is_some() {
        patch.fade_out = Some(integer(value, "fadeOut", 0, max)?);
    }
    if value.get("offsetFraction").is_some() {
        patch.offset_fraction = Some(number(value, "offsetFraction", -0.5, 0.5)? as f32);
    }
    if value.get("gain").is_some() {
        patch.gain = Some(number(value, "gain", 0.0, 64.0)? as f32);
    }
    if value.get("pan").is_some() {
        patch.pan = Some(number(value, "pan", -1.0, 1.0)? as f32);
    }
    if value.get("pitch").is_some() {
        patch.pitch = Some(number(value, "pitch", -12.0, 12.0)? as f32);
    }
    if value.get("stretch").is_some() {
        patch.stretch = Some(number(value, "stretch", 0.01, 100.0)?);
    }
    if value.get("muted").is_some() {
        patch.muted = Some(boolean(value, "muted")?);
    }
    if value.get("reversed").is_some() {
        patch.reversed = Some(boolean(value, "reversed")?);
    }
    Ok(patch)
}

fn parse_edits(args: &Json) -> Result<Vec<Edit>, RemoteError> {
    fields(args, &["edits", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    let Some(input) = args.get("edits").and_then(Json::as_array) else {
        return Err(RemoteError::invalid("edits must contain between 1 and 128 Playlist edits"));
    };
    if input.is_empty() || input.len() > 128 {
        return Err(RemoteError::invalid("edits must contain between 1 and 128 Playlist edits"));
    }
    let mut edits = Vec::with_capacity(input.len());
    for value in input {
        fields(
            value,
            &[
                "action", "clipId", "kind", "pattern", "channel", "automation", "track", "start", "length", "offset",
                "fadeIn", "fadeOut", "offsetFraction", "gain", "pan", "pitch", "stretch", "muted", "reversed",
            ],
        )?;
        let action = string(value, "action")?;
        let action = match action.as_str() {
            "add" => Action::Add,
            "update" => Action::Update,
            "duplicate" => Action::Duplicate,
            "remove" => Action::Remove,
            _ => return Err(RemoteError::invalid("Playlist action must be add, update, duplicate or remove")),
        };
        let mut edit = Edit { action, patch: parse_patch(value)?, ..Default::default() };
        if action == Action::Add {
            if value.get("clipId").is_some() {
                return Err(RemoteError::invalid("Add allocates its own clipId"));
            }
            let kind = string(value, "kind")?;
            let (kind, source) = match kind.as_str() {
                "pattern" => (lynx_core::song::clip::ClipKind::Pattern, "pattern"),
                "audio" => (lynx_core::song::clip::ClipKind::Audio, "channel"),
                "automation" => (lynx_core::song::clip::ClipKind::Automation, "automation"),
                _ => return Err(RemoteError::invalid("Playlist kind must be pattern, audio or automation")),
            };
            edit.kind = kind;
            edit.source = integer(value, source, 0, 1_000_000)? as i32;
            for key in ["pattern", "channel", "automation"] {
                if key != source && value.get(key).is_some() {
                    return Err(RemoteError::invalid("A clip may name only the source matching its kind"));
                }
            }
        } else {
            edit.clip_id = clip_identity(value)?;
            for key in ["kind", "pattern", "channel", "automation"] {
                if value.get(key).is_some() {
                    return Err(RemoteError::invalid("Existing clip kind/source cannot be reassigned; remove and add instead"));
                }
            }
        }
        edits.push(edit);
    }
    Ok(edits)
}

fn inspect(song: &lynx_core::song::song::Song, args: &Json) -> Result<Json, RemoteError> {
    fields(args, &["offset", "limit", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    let offset = if args.get("offset").is_some() { integer(args, "offset", 0, 100_000)? as usize } else { 0 };
    let limit = if args.get("limit").is_some() { integer(args, "limit", 1, 1000)? as usize } else { 250 };
    let clips: Vec<Json> = song
        .playlist
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(i, clip)| clip_value(clip, i as i32))
        .collect();
    let mut track_count = (playlist::MAX_TRACK as usize + 1).min(song.playlist_tracks.len());
    for clip in song.playlist.iter() {
        if clip.track >= 0 && clip.track <= playlist::MAX_TRACK {
            track_count = track_count.max(clip.track as usize + 1);
        }
    }
    let tracks: Vec<Json> = (0..track_count)
        .map(|i| {
            let track = song.playlist_tracks.get(i).cloned().unwrap_or_default();
            use lynx_core::song::links::PlaylistTrackMode;
            let mode = match track.mode {
                PlaylistTrackMode::Audio => "audio",
                PlaylistTrackMode::Instrument => "instrument",
                PlaylistTrackMode::Unassigned => "unassigned",
            };
            object([
                ("index", Json::Number(i as f64)),
                ("name", Json::String(track.name)),
                ("muted", Json::Bool(track.muted)),
                ("mode", Json::String(mode.into())),
                ("mixer", Json::Number(track.mixer_track as f64)),
                ("channel", Json::Number(track.channel as f64)),
                ("lockedToContent", Json::Bool(track.locked_to_content)),
            ])
        })
        .collect();
    const MAX_SOURCES: usize = 4096;
    let arrangements: Vec<Json> = song
        .arrangements
        .iter()
        .enumerate()
        .take(MAX_SOURCES)
        .map(|(i, arrangement)| {
            let current = i as i32 == song.current_arrangement;
            object([
                ("index", Json::Number(i as f64)),
                ("arrangementId", Json::String(lynx_core::song::session_ids::to_hex(arrangement.uid))),
                ("name", Json::String(arrangement.name.clone())),
                ("current", Json::Number(if current { 1.0 } else { 0.0 })),
                ("clipCount", Json::Number(if current { song.playlist.size() as f64 } else { arrangement.clips.size() as f64 })),
            ])
        })
        .collect();
    let patterns: Vec<Json> = song
        .patterns
        .iter()
        .enumerate()
        .take(MAX_SOURCES)
        .map(|(i, pattern)| {
            object([
                ("index", Json::Number(i as f64)),
                ("name", Json::String(pattern.name.clone())),
                ("length", Json::Number(pattern.effective_length(song.meter()) as f64)),
            ])
        })
        .collect();
    let audio: Vec<Json> = song
        .channels
        .iter()
        .enumerate()
        .filter(|(_, c)| c.instrument == lynx_core::song::channel::InstrumentKind::AudioClip)
        .take(MAX_SOURCES)
        .map(|(i, channel)| {
            object([
                ("index", Json::Number(i as f64)),
                ("name", Json::String(channel.name.clone())),
                ("mixer", Json::Number(channel.mixer_track as f64)),
            ])
        })
        .collect();
    let automations: Vec<Json> = song
        .automations
        .iter()
        .enumerate()
        .take(MAX_SOURCES)
        .map(|(i, automation)| {
            object([
                ("index", Json::Number(i as f64)),
                ("name", Json::String(automation.name.clone())),
                ("length", Json::Number(automation.length() as f64)),
            ])
        })
        .collect();
    let audio_total = song
        .channels
        .iter()
        .filter(|c| c.instrument == lynx_core::song::channel::InstrumentKind::AudioClip)
        .count();
    Ok(object([
        ("currentArrangement", Json::Number(song.current_arrangement as f64)),
        ("arrangements", Json::Array(arrangements)),
        ("arrangementsTotal", Json::Number(song.arrangements.len() as f64)),
        ("tracks", Json::Array(tracks)),
        ("clips", Json::Array(clips.clone())),
        ("totalClips", Json::Number(song.playlist.size() as f64)),
        ("offset", Json::Number(offset as f64)),
        ("limit", Json::Number(limit as f64)),
        ("hasMore", Json::Bool(offset + clips.len() < song.playlist.size())),
        ("patterns", Json::Array(patterns)),
        ("audioChannels", Json::Array(audio)),
        ("automations", Json::Array(automations)),
        ("ppq", Json::Number(lynx_core::song::meter::PPQ as f64)),
        ("patternsTotal", Json::Number(song.patterns.len() as f64)),
        ("audioChannelsTotal", Json::Number(audio_total as f64)),
        ("automationsTotal", Json::Number(song.automations.size() as f64)),
        (
            "sourceListsTruncated",
            Json::Bool(
                song.patterns.len() > MAX_SOURCES
                    || audio_total > MAX_SOURCES
                    || song.automations.size() > MAX_SOURCES
                    || song.arrangements.len() > MAX_SOURCES,
            ),
        ),
    ]))
}

pub fn dispatch_remote_playlist<H: ControlHost>(
    host: &mut H,
    op: &str,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    if op == "playlist.inspect" {
        return inspect(host.song(), args);
    }
    if op != "playlist.edit" {
        return Err(RemoteError::invalid("Unsupported Playlist operation"));
    }
    if host.playing() || host.is_recording() {
        return Err(RemoteError::invalid("Stop playback and recording before editing the Playlist"));
    }
    let transaction = playlist::apply(host.song(), &parse_edits(args)?).map_err(RemoteError::invalid)?;
    let changed = transaction.song.playlist != host.song().playlist;
    if changed {
        let playlist = transaction.song.playlist.clone();
        let next_uid = transaction.song.next_uid;
        host.edit_song(
            &mut |song| {
                song.playlist = playlist.clone();
                song.next_uid = next_uid;
                Ok(())
            },
            cancelled,
        )?;
    }
    let created: Vec<Json> = transaction
        .created
        .iter()
        .map(|id| Json::String(lynx_core::song::session_ids::to_hex(*id)))
        .collect();
    Ok(object([
        ("changed", Json::Bool(changed)),
        ("createdClipIds", Json::Array(created)),
        ("updated", Json::Number(transaction.updated as f64)),
        ("removed", Json::Number(transaction.removed as f64)),
        ("totalClips", Json::Number(host.song().playlist.size() as f64)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestHost;

    #[test]
    fn inspect_and_add() {
        let mut host = TestHost::new();
        let inspect = dispatch_remote_playlist(&mut host, "playlist.inspect", &Json::Object(Vec::new()), &|| false).unwrap();
        assert_eq!(inspect.get("totalClips").and_then(Json::as_f64), Some(0.0));
        assert_eq!(inspect.get("ppq").and_then(Json::as_f64), Some(lynx_core::song::meter::PPQ as f64));

        let args = Json::from_text(
            r#"{"edits":[{"action":"add","kind":"pattern","pattern":0,"track":0,"start":0,"length":960}],
                "expectedProjectId":"project","expectedRevision":9,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        let result = dispatch_remote_playlist(&mut host, "playlist.edit", &args, &|| false).unwrap();
        assert_eq!(result.get("changed").and_then(Json::as_bool), Some(true));
        assert_eq!(result.get("createdClipIds").and_then(Json::as_array).map(|a| a.len()), Some(1));
        assert_eq!(host.song.playlist.size(), 1);

        let bad = Json::from_text(
            r#"{"edits":[{"action":"add","kind":"pattern","pattern":0,"track":0,"start":0,"length":960,"gain":2}],
                "expectedProjectId":"project","expectedRevision":10,"expectedEpoch":"epoch"}"#,
        )
        .unwrap();
        assert!(dispatch_remote_playlist(&mut host, "playlist.edit", &bad, &|| false).is_err());
    }

    // RemotePlaylistControl.cpp: inspect paging and the edit parser's identity/action gates.
    #[test]
    fn inspect_pages_and_edit_rejects_bad_identities() {
        let mut host = TestHost::new();
        for uid in 1..=3 {
            host.song.playlist.push(lynx_core::song::clip::Clip { length: 960, uid, ..Default::default() });
        }
        let page = dispatch_remote_playlist(
            &mut host,
            "playlist.inspect",
            &Json::from_text(r#"{"offset":1,"limit":1}"#).unwrap(),
            &|| false,
        )
        .unwrap();
        assert_eq!(page.get("clips").and_then(Json::as_array).map(|a| a.len()), Some(1));
        assert_eq!(page.get("totalClips").and_then(Json::as_f64), Some(3.0));
        assert_eq!(page.get("offset").and_then(Json::as_f64), Some(1.0));
        assert_eq!(page.get("limit").and_then(Json::as_f64), Some(1.0));
        assert_eq!(page.get("hasMore").and_then(Json::as_bool), Some(true));
        let last = dispatch_remote_playlist(
            &mut host,
            "playlist.inspect",
            &Json::from_text(r#"{"offset":3,"limit":10}"#).unwrap(),
            &|| false,
        )
        .unwrap();
        assert_eq!(last.get("clips").and_then(Json::as_array).map(|a| a.len()), Some(0));
        assert_eq!(last.get("hasMore").and_then(Json::as_bool), Some(false));
        for bad in [r#"{"offset":-1}"#, r#"{"limit":0}"#, r#"{"limit":1001}"#, r#"{"offset":1.5}"#, r#"{"future":1}"#] {
            assert!(dispatch_remote_playlist(&mut host, "playlist.inspect", &Json::from_text(bad).unwrap(), &|| false).is_err());
        }

        let edit = |text: &str| Json::from_text(text).unwrap();
        for bad in [
            r#"{"edits":[{"action":"update","clipId":"abc"}]}"#,
            r#"{"edits":[{"action":"update","clipId":"0000000000000000"}]}"#,
            r#"{"edits":[{"action":"bogus","clipId":"0000000000000001"}]}"#,
            r#"{"edits":[{"action":"add","clipId":"0000000000000001","kind":"pattern","pattern":0,"track":0,"start":0,"length":960}]}"#,
            r#"{"edits":[]}"#,
        ] {
            assert!(dispatch_remote_playlist(&mut host, "playlist.edit", &edit(bad), &|| false).is_err(), "{bad}");
        }
        host.playing = true;
        let playing = edit(r#"{"edits":[{"action":"update","clipId":"0000000000000001","start":0}]}"#);
        assert!(dispatch_remote_playlist(&mut host, "playlist.edit", &playing, &|| false).is_err());
    }

    // RemotePlaylistControl.cpp `inspect`: the clip row keeps every saved property and the
    // track/source tables report their bounded counts.
    #[test]
    fn inspect_reports_clip_track_and_source_tables() {
        let mut host = TestHost::new();
        host.song.playlist_tracks.resize(3, Default::default());
        host.song.playlist_tracks[1].name = "Audio".into();
        host.song.playlist_tracks[1].mode = lynx_core::song::links::PlaylistTrackMode::Audio;
        host.song.playlist_tracks[1].mixer_track = 2;
        host.song.playlist_tracks[1].channel = 0;
        host.song.playlist_tracks[1].locked_to_content = true;
        host.song.automations.push(Default::default());
        host.song.arrangements.clear();
        host.song.arrangements.push(Default::default());
        let clip = lynx_core::song::clip::Clip {
            kind: lynx_core::song::clip::ClipKind::Audio,
            channel: 0,
            track: 2,
            start: 100,
            length: 960,
            offset: 7,
            offset_fraction: 0.25,
            fade_in: 10,
            fade_out: 20,
            gain: 1.5,
            pan: -0.5,
            pitch: 3.0,
            reversed: true,
            muted: true,
            stretch: 1.25,
            crossfade_in: 4,
            crossfade_out: 5,
            uid: 42,
            ..Default::default()
        };
        host.song.playlist.push(clip.clone());

        let result = dispatch_remote_playlist(
            &mut host,
            "playlist.inspect",
            &Json::from_text(r#"{"offset":0,"limit":10}"#).unwrap(),
            &|| false,
        )
        .unwrap();
        let row = &result.get("clips").and_then(Json::as_array).unwrap()[0];
        assert_eq!(row.get("index").and_then(Json::as_f64), Some(0.0));
        assert_eq!(row.get("clipId").and_then(Json::as_str), Some("000000000000002a"));
        assert_eq!(row.get("kind").and_then(Json::as_str), Some("audio"));
        assert_eq!(row.get("channel").and_then(Json::as_f64), Some(0.0));
        assert_eq!(row.get("track").and_then(Json::as_f64), Some(2.0));
        assert_eq!(row.get("start").and_then(Json::as_f64), Some(100.0));
        assert_eq!(row.get("length").and_then(Json::as_f64), Some(960.0));
        assert_eq!(row.get("offset").and_then(Json::as_f64), Some(7.0));
        assert_eq!(row.get("offsetFraction").and_then(Json::as_f64), Some(0.25));
        assert_eq!(row.get("fadeIn").and_then(Json::as_f64), Some(10.0));
        assert_eq!(row.get("fadeOut").and_then(Json::as_f64), Some(20.0));
        assert_eq!(row.get("gain").and_then(Json::as_f64), Some(1.5));
        assert_eq!(row.get("pan").and_then(Json::as_f64), Some(-0.5));
        assert_eq!(row.get("pitch").and_then(Json::as_f64), Some(3.0));
        assert_eq!(row.get("muted").and_then(Json::as_bool), Some(true));
        assert_eq!(row.get("reversed").and_then(Json::as_bool), Some(true));
        assert_eq!(row.get("stretch").and_then(Json::as_f64), Some(1.25));
        assert_eq!(row.get("crossfadeIn").and_then(Json::as_f64), Some(4.0));
        assert_eq!(row.get("crossfadeOut").and_then(Json::as_f64), Some(5.0));
        let tracks = result.get("tracks").and_then(Json::as_array).unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[1].get("name").and_then(Json::as_str), Some("Audio"));
        assert_eq!(tracks[1].get("mode").and_then(Json::as_str), Some("audio"));
        assert_eq!(tracks[1].get("lockedToContent").and_then(Json::as_bool), Some(true));
        assert_eq!(result.get("patternsTotal").and_then(Json::as_f64), Some(1.0));
        assert_eq!(result.get("audioChannelsTotal").and_then(Json::as_f64), Some(0.0));
        assert_eq!(result.get("automationsTotal").and_then(Json::as_f64), Some(1.0));
        assert_eq!(result.get("arrangementsTotal").and_then(Json::as_f64), Some(1.0));
        assert_eq!(result.get("sourceListsTruncated").and_then(Json::as_bool), Some(false));
    }
}

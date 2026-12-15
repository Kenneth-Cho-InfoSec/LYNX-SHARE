//! Online Sessions project packages (`.lynxpack`). Port of `src/engine/SessionPack.{h,cpp}`.
//!
//! Boundary: `ProjectFile` (`toJson` / `load`), `PluginHost`, `Safety::referencedSamples`,
//! `applyRelocations`, `NativeData`, and `ExportJob` live outside `lynx-engine-d`, so the
//! functions here take callbacks for project serialization/loading, sample relocation, and
//! plugin lookup. The archive is `lynx-formats`' ZIP reader/writer and `safe_write::write_data`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use lynx_core::song::meter::PPQ;
use lynx_core::song::project::SessionParticipant;
use lynx_core::song::session_ids::tag_of;
use lynx_core::cowvector::CowVector;
use lynx_core::song::automation::leveladjust;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{
    AutomationTargetKind, ChannelDef, ClipKind, EffectKind, EffectSlot, InstrumentKind,
    MixerTrack, PatcherDoc, PluginRef, Song, StandIn,
};
use lynx_formats::zip::{self, NewEntry, Reader};

use crate::json::{self, Value};
use crate::live_session::{
    channel_uses_plugin, insert_uses_plugin, plugins_of_channel, plugins_of_mixer,
};
use crate::project_package::{file_name, legal_file_name};
use crate::remote_auth::{sha256_hex, Sha256Stream};
use crate::safe_write;

pub const EXTENSION: &str = ".lynxpack";
pub const FORMAT_VERSION: i32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaEntry {
    pub id: String,
    pub name: String,
    pub size: i64,
    pub entry: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginIdentity {
    pub r#ref: String,
    pub name: String,
    pub format: String,
    pub manufacturer: String,
    pub version: String,
    pub file: String,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub instrument: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub part: bool,
    pub lynx_version: String,
    pub project_name: String,
    pub project_id: String,
    pub created: String,
    pub from: SessionParticipant,
    pub to: SessionParticipant,
    pub media: Vec<MediaEntry>,
    pub plugins: Vec<PluginIdentity>,
    pub missing: Vec<String>,
    pub stand_ins: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderItem {
    pub insert: bool,
    pub index: usize,
    pub timeline: bool,
    pub name: String,
    pub plugins: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rendered {
    pub insert: bool,
    pub uid: u64,
    pub index: usize,
    pub stand_ins: Vec<StandIn>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteResult {
    pub media: usize,
    pub duplicates: usize,
    pub bytes: i64,
    pub missing: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Opened {
    pub manifest: Manifest,
    pub folder: PathBuf,
    pub project: PathBuf,
    pub song: Song,
    pub corrupt: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginReport {
    pub found: Vec<String>,
    pub other_version: Vec<String>,
    pub missing: Vec<String>,
}

fn colour_hex(c: u32) -> String {
    format!("{:06x}", c & 0x00FF_FFFF)
}

fn colour_from(v: Option<&Value>) -> u32 {
    let s = v.and_then(Value::as_str).unwrap_or("");
    let hex: String = s.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    let val = u32::from_str_radix(&hex, 16).unwrap_or(0);
    0xFF00_0000 | val
}

fn participant_to_value(p: &SessionParticipant) -> Value {
    let mut fields = vec![
        ("tag".to_string(), Value::from(p.tag as i64)),
        ("name".to_string(), Value::from(p.name.as_str())),
        ("colour".to_string(), Value::from(colour_hex(p.colour))),
    ];
    if p.insert_count > 0 {
        fields.push((
            "inserts".to_string(),
            Value::Array(vec![
                Value::from(p.insert_first as i64),
                Value::from(p.insert_count as i64),
            ]),
        ));
    }
    if p.row_count > 0 {
        fields.push((
            "rows".to_string(),
            Value::Array(vec![
                Value::from(p.row_first as i64),
                Value::from(p.row_count as i64),
            ]),
        ));
    }
    fields.push(("keepFull".to_string(), Value::Bool(p.keep_full)));
    Value::Object(fields)
}

fn participant_from_value(v: &Value) -> SessionParticipant {
    let mut p = SessionParticipant::default();
    let tag = v.get("tag").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    p.tag = tag.clamp(0, 0x00FF_FFFF) as u32;
    p.name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    p.colour = colour_from(v.get("colour"));
    if let Some(arr) = v.get("inserts").and_then(Value::as_array) {
        if arr.len() == 2 {
            p.insert_first = arr[0].as_f64().unwrap_or(0.0) as i32;
            p.insert_count = arr[1].as_f64().unwrap_or(0.0) as i32;
        }
    }
    if let Some(arr) = v.get("rows").and_then(Value::as_array) {
        if arr.len() == 2 {
            p.row_first = arr[0].as_f64().unwrap_or(0.0) as i32;
            p.row_count = arr[1].as_f64().unwrap_or(0.0) as i32;
        }
    }
    p.keep_full = v.get("keepFull").and_then(Value::as_bool).unwrap_or(false);
    p
}

pub fn manifest_to_json(m: &Manifest) -> String {
    let mut fields = vec![
        ("format".to_string(), Value::from("lynxpack")),
        ("version".to_string(), Value::from(FORMAT_VERSION as i64)),
        (
            "kind".to_string(),
            Value::from(if m.part { "part" } else { "project" }),
        ),
        ("lynxVersion".to_string(), Value::from(m.lynx_version.as_str())),
        ("projectName".to_string(), Value::from(m.project_name.as_str())),
        ("projectId".to_string(), Value::from(m.project_id.as_str())),
        ("created".to_string(), Value::from(m.created.as_str())),
        ("from".to_string(), participant_to_value(&m.from)),
    ];
    if !m.part {
        fields.push(("to".to_string(), participant_to_value(&m.to)));
    }
    let media = m
        .media
        .iter()
        .map(|e| {
            Value::Object(vec![
                ("id".to_string(), Value::from(e.id.as_str())),
                ("name".to_string(), Value::from(e.name.as_str())),
                ("size".to_string(), Value::from(e.size as f64)),
                ("entry".to_string(), Value::from(e.entry.as_str())),
            ])
        })
        .collect();
    fields.push(("media".to_string(), Value::Array(media)));

    let plugins = m
        .plugins
        .iter()
        .map(|p| {
            Value::Object(vec![
                ("ref".to_string(), Value::from(p.r#ref.as_str())),
                ("name".to_string(), Value::from(p.name.as_str())),
                ("format".to_string(), Value::from(p.format.as_str())),
                ("manufacturer".to_string(), Value::from(p.manufacturer.as_str())),
                ("version".to_string(), Value::from(p.version.as_str())),
                ("file".to_string(), Value::from(p.file.as_str())),
                ("uniqueId".to_string(), Value::from(p.unique_id as i64)),
                ("deprecatedUid".to_string(), Value::from(p.deprecated_uid as i64)),
                ("instrument".to_string(), Value::Bool(p.instrument)),
            ])
        })
        .collect();
    fields.push(("plugins".to_string(), Value::Array(plugins)));

    if !m.missing.is_empty() {
        fields.push((
            "missing".to_string(),
            Value::Array(m.missing.iter().map(|s| Value::from(s.as_str())).collect()),
        ));
    }
    fields.push(("standIns".to_string(), Value::from(m.stand_ins as i64)));
    json::stringify(&Value::Object(fields))
}

pub fn manifest_from_json(text: &str) -> Result<Manifest, String> {
    let root = json::parse(text).map_err(|_| "not a LYNX SHARE package".to_string())?;
    if root.get("format").and_then(Value::as_str) != Some("lynxpack") {
        return Err("not a LYNX SHARE package".to_string());
    }
    let version = root.get("version").and_then(Value::as_f64).unwrap_or(0.0) as i32;
    if version > FORMAT_VERSION {
        return Err("the package was made by a newer LYNX SHARE".to_string());
    }
    let mut m = Manifest {
        part: root.get("kind").and_then(Value::as_str) == Some("part"),
        lynx_version: root
            .get("lynxVersion")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        project_name: root
            .get("projectName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        project_id: root
            .get("projectId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        created: root
            .get("created")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        from: root
            .get("from")
            .map(participant_from_value)
            .unwrap_or_default(),
        to: root
            .get("to")
            .map(participant_from_value)
            .unwrap_or_default(),
        media: Vec::new(),
        plugins: Vec::new(),
        missing: Vec::new(),
        stand_ins: root
            .get("standIns")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as i32,
    };

    if let Some(media) = root.get("media").and_then(Value::as_array) {
        for o in media {
            m.media.push(MediaEntry {
                id: o.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                name: o.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                size: o.get("size").and_then(Value::as_f64).unwrap_or(0.0) as i64,
                entry: o.get("entry").and_then(Value::as_str).unwrap_or("").to_string(),
            });
        }
    }

    if let Some(plugins) = root.get("plugins").and_then(Value::as_array) {
        for o in plugins {
            m.plugins.push(PluginIdentity {
                r#ref: o.get("ref").and_then(Value::as_str).unwrap_or("").to_string(),
                name: o.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                format: o.get("format").and_then(Value::as_str).unwrap_or("").to_string(),
                manufacturer: o
                    .get("manufacturer")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                version: o
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                file: o.get("file").and_then(Value::as_str).unwrap_or("").to_string(),
                unique_id: o.get("uniqueId").and_then(Value::as_f64).unwrap_or(0.0) as i32,
                deprecated_uid: o
                    .get("deprecatedUid")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as i32,
                instrument: o
                    .get("instrument")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }

    if let Some(missing) = root.get("missing").and_then(Value::as_array) {
        for s in missing {
            if let Some(text) = s.as_str() {
                m.missing.push(text.to_string());
            }
        }
    }

    Ok(m)
}

fn plugin_names(refs: &[&PluginRef]) -> String {
    let mut out = String::new();
    for r in refs {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&r.name);
    }
    out
}

fn all_installed(refs: &[&PluginRef], is_installed: &dyn Fn(&PluginRef) -> bool) -> bool {
    !refs.is_empty() && refs.iter().all(|r| is_installed(r))
}

/// The stand-ins a package needs: the channels and inserts with a third-party plugin that is
/// installed here — of participant `only_tag`'s area, or of everyone's (`0`).
pub fn plan_renders(
    song: &Song,
    is_installed: impl Fn(&PluginRef) -> bool,
    needs_timeline: impl Fn(&Song, usize) -> bool,
    only_tag: u32,
) -> Vec<RenderItem> {
    let mut items = Vec::new();
    let who = song.session.find(only_tag);
    for (c, ch) in song.channels.iter().enumerate() {
        if !channel_uses_plugin(ch) || (only_tag != 0 && tag_of(ch.uid) != only_tag) {
            continue;
        }
        let mut refs = Vec::new();
        plugins_of_channel(ch, &mut refs);
        if !all_installed(&refs, &is_installed) {
            continue;
        }
        items.push(RenderItem {
            insert: false,
            index: c,
            timeline: needs_timeline(song, c),
            name: ch.name.clone(),
            plugins: plugin_names(&refs),
        });
    }
    for (t, track) in song.mixer.iter().enumerate().skip(1) {
        if !insert_uses_plugin(track)
            || (only_tag != 0 && who.is_none_or(|p| !p.owns_insert(t as i32)))
        {
            continue;
        }
        let mut refs = Vec::new();
        plugins_of_mixer(track, &mut refs);
        if !all_installed(&refs, &is_installed) {
            continue;
        }
        items.push(RenderItem {
            insert: true,
            index: t,
            timeline: true,
            name: if track.name.is_empty() {
                format!("Insert {t}")
            } else {
                track.name.clone()
            },
            plugins: plugin_names(&refs),
        });
    }
    items
}

/// Puts the renders on the song (by uid for channels).
pub fn apply(song: &mut Song, rendered: &[Rendered]) {
    for r in rendered {
        if r.insert {
            if r.index > 0 && r.index < song.mixer.len() {
                song.mixer.edit()[r.index].stand_ins = r.stand_ins.clone();
            }
            continue;
        }
        if r.uid != 0 {
            for c in song.channels.edit().iter_mut() {
                if c.uid == r.uid {
                    c.stand_ins = r.stand_ins.clone();
                }
            }
        }
    }
}

/// What a render of a stand-in source depends on (its JSON, notes, tempo, sample rate): a
/// stand-in with another hash is out of date. `pattern` = -1: a timeline stem. Port of
/// `sessionpack::sourceHash` (`SessionPack.cpp`); `to_json` is the caller's project serializer
/// (the C++ `ProjectFile::toJson (mini, false)` without the version stamp).
pub fn source_hash(
    song: &Song,
    insert: bool,
    index: i32,
    pattern: i32,
    sample_rate: f64,
    to_json: &dyn Fn(&Song) -> String,
) -> String {
    let mini = if !insert
        && pattern >= 0
        && index >= 0
        && (index as usize) < song.channels.size()
        && (pattern as usize) < song.patterns.len()
    {
        // a pattern stem: the channel (without what applies live), its notes in that pattern, the tempo and swing
        let mut mini = Song::default();
        mini.bpm = song.bpm;
        mini.beats_per_bar = song.beats_per_bar;
        mini.beat_unit = song.beat_unit;
        mini.swing = song.swing;
        mini.master_pitch = song.master_pitch;
        let mut c = song.channels[index as usize].clone();
        c.uid = 0;
        c.stand_ins.clear();
        c.name.clear();
        c.colour = 0;
        c.volume = 1.0;
        c.pan = 0.0;
        c.mixer_track = 0;
        c.muted = false;
        c.group = -1;
        mini.channels = CowVector::from_vec(vec![c]);
        let source = &song.patterns[pattern as usize];
        let mut p = Pattern::default();
        p.length_ticks = source.effective_length(song.meter());
        p.loop_on = source.loop_on;
        p.loop_mode = source.loop_mode;
        for n in source.notes.iter() {
            if n.channel == index {
                let mut n = n.clone();
                n.channel = 0;
                p.notes.push(n);
            }
        }
        for l in &source.channel_loops {
            if l.channel == index {
                p.channel_loops.push(lynx_core::song::pattern::ChannelLoop { channel: 0, ..*l });
            }
        }
        for lane in &source.events {
            if lane.target.kind == AutomationTargetKind::ChannelParam && lane.target.index == index {
                let mut lane = lane.clone();
                lane.target.index = 0;
                p.events.push(lane);
            }
        }
        mini.patterns = vec![p];
        mini.mixer = CowVector::from_vec(Song::default_mixer(0));
        mini
    } else {
        // a timeline stem depends on the whole song (what plays into the insert, tempo automation...)
        let mut mini = song.clone();
        for c in mini.channels.edit().iter_mut() {
            c.stand_ins.clear();
            c.name.clear();
            c.colour = 0;
        }
        for t in mini.mixer.edit().iter_mut() {
            t.stand_ins.clear();
            t.colour = 0;
        }
        mini.session = Default::default();
        mini.info = Default::default();
        mini.project_id.clear();
        mini.next_uid = 0;
        mini.current_pattern = 0;
        mini.mode = PlayMode::Song;
        mini
    };
    // (JUCE's `String (sampleRate, 1)`: one decimal place)
    let json = format!(
        "{}|{}{}|{}|{:.1}",
        to_json(&mini),
        if insert { "insert " } else { "channel " },
        index,
        pattern,
        sample_rate
    );
    sha256_hex(json.as_bytes())
}

/// Whether a channel freeze of this instrument holds its volume / pan in the stems
/// (`freeze::levelsShapeSound`, `core/StandIns.cpp`): Harmless and Harmor shape their level
/// inside, so the channel level must be part of what the freeze was rendered from.
fn levels_shape_sound(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Harmless | InstrumentKind::Harmor)
}

/// What a channel's freeze depends on (instrument and settings, notes, where its patterns play,
/// the tempo, the sample rate): a `FreezeState` whose source has another value is out of date.
/// The plugin's saved state counts by its size only (a frozen plugin is not loaded, and nothing
/// can change it). Port of `sessionpack::freezeSource` (`SessionPack.cpp`).
///
/// `insert`: -1 = as the channel is frozen (`FreezeState::insert`), 0 = a channel freeze,
/// > 0 = a track freeze through that insert (then the channel's volume / pan, the insert's
/// effects, what drives them and whether the freeze still holds count too). `why_not_track` is
/// the caller's `freeze::whyNotTrack` verdict (used only for a channel still on that insert).
pub fn freeze_source(
    song: &Song,
    channel: i32,
    sample_rate: f64,
    insert: i32,
    to_json: &dyn Fn(&Song) -> String,
    why_not_track: &dyn Fn(&Song, i32) -> Option<String>,
) -> String {
    if channel < 0 || channel as usize >= song.channels.size() {
        return String::new();
    }
    let source_channel = &song.channels[channel as usize];
    // a levels freeze (FreezeState::levels): the channel's volume / pan are in the stems
    let (insert, levels) = if insert < 0 {
        (
            source_channel.freeze.insert,
            source_channel.freeze.insert == 0 && source_channel.freeze.levels,
        )
    } else {
        (insert, insert == 0 && levels_shape_sound(source_channel.instrument))
    };
    // a track freeze: the volume / pan and the insert's effects are in the stems, and so is what drives them
    let track = insert > 0 && (insert as usize) < song.mixer.size();
    let is_level_target = |t: &lynx_core::song::AutomationTarget| {
        (t.kind == AutomationTargetKind::ChannelVolume
            || t.kind == AutomationTargetKind::ChannelPan
            || (t.kind == AutomationTargetKind::ChannelAdjust
                && (t.param == leveladjust::PAN || t.param == leveladjust::VOLUME)))
            && t.index == channel
    };
    let drives_track = |t: &lynx_core::song::AutomationTarget| {
        if levels {
            return is_level_target(t);
        }
        if !track {
            return false;
        }
        let effects = (t.kind == AutomationTargetKind::EffectParam
            || t.kind == AutomationTargetKind::EffectMix)
            && t.index == insert;
        is_level_target(t) || effects
    };
    let remapped = |mut t: lynx_core::song::AutomationTarget| {
        t.index = if t.index == insert
            && (t.kind == AutomationTargetKind::EffectParam
                || t.kind == AutomationTargetKind::EffectMix)
        {
            1
        } else {
            0
        };
        t
    };
    let mut mini = Song::default();
    mini.bpm = song.bpm;
    mini.beats_per_bar = song.beats_per_bar;
    mini.beat_unit = song.beat_unit;
    mini.swing = song.swing;
    mini.master_pitch = song.master_pitch;
    let mut c = source_channel.clone();
    c.uid = 0;
    c.stand_ins.clear();
    c.freeze = Default::default();
    c.name.clear();
    c.colour = 0;
    c.icon = 0;
    if !track && !levels {
        c.volume = 1.0; // (volume, pan, mute and the insert apply live)
        c.pan = 0.0;
    }
    c.mixer_track = if track { 1 } else { 0 };
    c.muted = false;
    c.group = -1;
    let state_bytes = c.plugin.state.size();
    c.plugin.state.clear();
    mini.channels = CowVector::from_vec(vec![c]);
    // every pattern keeps its number (the clips refer to it), holding only what this channel plays in it
    let mut plays = vec![false; song.patterns.len()];
    for p in 0..song.patterns.len() {
        let source = &song.patterns[p];
        let mut q = Pattern::default();
        for n in source.notes.iter() {
            if n.channel == channel {
                let mut n = n.clone();
                n.channel = 0;
                q.notes.push(n);
            }
        }
        plays[p] = !q.notes.is_empty();
        if plays[p] {
            q.length_ticks = source.effective_length(song.meter());
            q.loop_on = source.loop_on;
            q.loop_mode = source.loop_mode;
            for l in &source.channel_loops {
                if l.channel == channel {
                    q.channel_loops
                        .push(lynx_core::song::pattern::ChannelLoop { channel: 0, ..*l });
                }
            }
            for lane in &source.events {
                if lane.target.kind == AutomationTargetKind::Tempo
                    || (lane.target.kind == AutomationTargetKind::ChannelParam
                        && lane.target.index == channel)
                    || drives_track(&lane.target)
                {
                    let mut lane = lane.clone();
                    lane.target = remapped(lane.target);
                    q.events.push(lane);
                }
            }
        }
        mini.patterns.push(q);
    }
    // the automation that reaches the stem: the tempo and the instrument's own parameters
    let mut kept = vec![-1i32; song.automations.size()];
    for a in 0..song.automations.size() {
        let t = song.automations[a].target;
        if t.kind != AutomationTargetKind::Tempo
            && !(t.kind == AutomationTargetKind::ChannelParam && t.index == channel)
            && !drives_track(&t)
        {
            continue;
        }
        let mut copy = song.automations[a].clone();
        copy.uid = 0;
        copy.target = remapped(copy.target);
        kept[a] = mini.automations.size() as i32;
        mini.automations.push(copy);
    }
    let mut clips: Vec<lynx_core::song::Clip> = song.playlist.iter().cloned().collect();
    for block in lynx_core::song::patternblocks::as_clips(song) {
        clips.push(block); // (FL's legacy Pattern Blocks play as clips)
    }
    for mut clip in clips {
        match clip.kind {
            ClipKind::Pattern => {
                if clip.pattern < 0
                    || clip.pattern as usize >= plays.len()
                    || !plays[clip.pattern as usize]
                {
                    continue;
                }
                clip.muted = clip.muted || song.is_track_muted(clip.track);
            }
            ClipKind::Automation => {
                if clip.automation < 0
                    || clip.automation as usize >= kept.len()
                    || kept[clip.automation as usize] < 0
                {
                    continue;
                }
                clip.automation = kept[clip.automation as usize];
            }
            _ => continue,
        }
        clip.track = 0;
        clip.uid = 0;
        clip.grid_slot = -1;
        mini.playlist.push(clip);
    }
    mini.playlist.edit().sort_by(|a, b| a.start.cmp(&b.start)); // (stable, as the C++)
    // a Playlist clip may play through a groove of the pool; then the pool (its grooves and amount)
    // is part of what the stems were rendered from, so editing it makes the audio out of date
    if mini
        .playlist
        .iter()
        .any(|clip| clip.kind == ClipKind::Pattern && clip.groove != 0)
    {
        mini.grooves = song.grooves.clone();
    }
    mini.mixer = CowVector::from_vec(Song::default_mixer(0));
    let mut extra = String::new();
    if track {
        // the insert's effects (plugin states by their size, as the channel's: an unloaded plugin
        // cannot change), and whether the freeze still holds (the channel on that insert, nothing
        // else playing into it)
        let mut t = MixerTrack::default();
        t.effects = song.mixer[insert as usize].effects.clone();
        for e in t.effects.edit().iter_mut() {
            if e.kind == EffectKind::Plugin {
                extra.push_str(&format!("{},", e.plugin.state.size()));
                e.plugin.state.clear();
            }
        }
        t.chain_blend = song.mixer[insert as usize].chain_blend;
        let master = mini.mixer.iter().next().cloned().unwrap_or_default();
        mini.mixer = CowVector::from_vec(vec![master, t]);
        let taken = if source_channel.mixer_track != insert {
            "moved".to_string()
        } else {
            why_not_track(song, channel).unwrap_or_else(|| "holds".to_string())
        };
        extra.push_str(&format!("|track {insert}|{taken}"));
    }
    let json = format!(
        "{}|freeze|{}|{}|{:.1}{}",
        to_json(&mini),
        state_bytes,
        song.song_length(),
        sample_rate,
        extra
    );
    sha256_hex(json.as_bytes())
}

/// A file's SHA-256 (64 lower-case hex digits; empty when it cannot be read), read in 1 MiB pieces.
pub fn hash_file(path: &Path) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let mut hash = Sha256Stream::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return String::new(),
        }
    }
    hash.finish_hex()
}

/// A tick count as seconds at the song's tempo (`bpm` is never taken below 1).
pub fn ticks_to_seconds(song: &Song, ticks: i64) -> f64 {
    ticks as f64 * 60.0 / (song.bpm.max(1.0) * PPQ as f64)
}

/// The last sample above −100 dB at or after `from` within `[from, to)`, plus one; `from` when
/// the range is silent. `channels` are the buffer's channel samples.
pub fn sound_end(channels: &[&[f32]], from: usize, to: usize) -> usize {
    let samples = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    let end = to.min(samples);
    let mut i = end;
    while i > from {
        i -= 1;
        if channels.iter().any(|c| c[i].abs() > 1.0e-5) {
            return i + 1;
        }
    }
    from
}

/// The file at an absolute path (as `juce::File::isAbsolutePath` decides it); `None` otherwise.
pub fn file_of(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if p.is_absolute() {
        Some(p.to_path_buf())
    } else {
        None
    }
}

/// Whether two paths name the same file, compared as text ignoring case (JUCE's
/// `File::getFullPathName().equalsIgnoreCase`).
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Whether `path` (absolute) names a file inside `root`.
///
/// Rejects `..` and any folder named only with dots and spaces (Windows drops trailing dots and
/// spaces, so `. .` or `... ` can climb like `..`).
pub fn inside_folder(path: &str, root: &Path) -> bool {
    if root.as_os_str().is_empty() || path.is_empty() {
        return false;
    }
    for part in path.split(['/', '\\']) {
        if !part.is_empty() && part.trim_end_matches(['.', ' ']).is_empty() {
            return false;
        }
    }
    let candidate = Path::new(path);
    if !candidate.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        let c_lower = path.to_lowercase();
        let r_lower = root.to_string_lossy().to_lowercase();
        Path::new(&c_lower).starts_with(Path::new(&r_lower))
    }
    #[cfg(not(windows))]
    {
        candidate.starts_with(root) && candidate != root
    }
}

/// Confines a received song so it may only read its own media (or `engine_files` / native data).
pub fn confine(
    song: &mut Song,
    folder: &Path,
    engine_files: Option<&Path>,
    referenced_samples: &[String],
    apply_relocations: impl FnOnce(&mut Song, &BTreeMap<String, String>),
    is_own_native: impl Fn(&str) -> bool,
    locate_native: impl Fn(&str) -> Option<String>,
    factory_data: Option<&Path>,
) {
    let inside = |path: &str| inside_folder(path, folder);
    let within = |path: &str| {
        inside(path) || engine_files.is_some_and(|ef| inside_folder(path, ef))
    };
    let missing_path = |path: &str| -> String {
        let name = legal_file_name(file_name(path));
        folder
            .join("missing")
            .join(name)
            .to_string_lossy()
            .into_owned()
    };

    let mut outside = BTreeMap::new();
    for path in referenced_samples {
        if !inside(path) {
            outside.insert(path.clone(), missing_path(path));
        }
    }
    if !outside.is_empty() {
        apply_relocations(song, &outside);
    }

    let engine_only = |path: &mut String| {
        if path.is_empty() || within(path) || is_own_native(path) {
            return;
        }
        if let (Some(here), Some(root)) = (locate_native(path), factory_data) {
            if inside_folder(&here, root) {
                *path = here;
                return;
            }
        }
        *path = missing_path(path);
    };

    fn walk_slot(slot: &mut EffectSlot, engine_only: &dyn Fn(&mut String)) {
        engine_only(&mut slot.sample_path);
        for b in slot.branches.iter_mut() {
            for child in &mut b.chain {
                walk_slot(child, engine_only);
            }
        }
        walk_doc(&mut slot.patcher, engine_only);
    }

    fn walk_doc(doc: &mut PatcherDoc, engine_only: &dyn Fn(&mut String)) {
        for n in doc.nodes.edit().iter_mut() {
            if n.generator {
                walk_channel(&mut n.channel, engine_only);
            } else {
                walk_slot(&mut n.effect, engine_only);
            }
            for h in &mut n.bus_heads {
                if let Some(head) = h.head.as_mut() {
                    walk_slot(head, engine_only);
                }
            }
        }
    }

    fn walk_channel(c: &mut ChannelDef, engine_only: &dyn Fn(&mut String)) {
        engine_only(&mut c.sample_path);
        for z in c.zones.iter_mut() {
            engine_only(&mut z.path);
        }
        for s in &mut c.stand_ins {
            engine_only(&mut s.path);
        }
        walk_doc(&mut c.patcher, engine_only);
    }

    for c in song.channels.edit().iter_mut() {
        walk_channel(c, &engine_only);
    }
    for t in song.mixer.edit().iter_mut() {
        for s in t.effects.edit().iter_mut() {
            walk_slot(s, &engine_only);
        }
        for s in &mut t.stand_ins {
            engine_only(&mut s.path);
        }
        if !t.record_to.is_empty() && !inside(&t.record_to) {
            t.record_to.clear();
        }
    }
    song.data_folder.clear();
}

/// Writes a `.lynxpack` package atomically via `safe_write::write_data`.
pub fn write(
    song: &Song,
    mut manifest: Manifest,
    referenced_samples: &[String],
    apply_relocations: impl FnOnce(&mut Song, &BTreeMap<String, String>),
    portable_identity: impl Fn(&PluginRef) -> Option<PluginIdentity>,
    to_json: impl FnOnce(&Song) -> String,
    file: &Path,
) -> Result<WriteResult, String> {
    let mut result = WriteResult::default();
    manifest.media.clear();
    manifest.plugins.clear();
    manifest.missing.clear();
    manifest.project_id = song.project_id.clone();

    let mut packed = song.clone();
    let mut relink = BTreeMap::new();
    let mut entry_of_hash: HashMap<String, String> = HashMap::new();
    let mut entries = Vec::new();

    for original in referenced_samples {
        let source = Path::new(original);
        if !source.is_absolute() || !source.is_file() {
            result.missing.push(original.clone());
            continue;
        }
        let hash = hash_file(source);
        if hash.is_empty() {
            result.missing.push(original.clone());
            continue;
        }
        let entry = if let Some(existing) = entry_of_hash.get(&hash) {
            result.duplicates += 1;
            existing.clone()
        } else {
            let ext = source
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_lowercase()))
                .unwrap_or_default();
            let entry = format!("media/{hash}{ext}");
            let data = std::fs::read(source)
                .map_err(|e| format!("could not read {}: {e}", source.display()))?;
            let size = data.len() as i64;
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            entries.push(NewEntry {
                name: entry.clone(),
                data,
            });
            entry_of_hash.insert(hash.clone(), entry.clone());
            manifest.media.push(MediaEntry {
                id: format!("sha256-{hash}"),
                name,
                size,
                entry: entry.clone(),
            });
            result.media += 1;
            result.bytes += size;
            entry
        };
        relink.insert(original.clone(), entry);
    }
    apply_relocations(&mut packed, &relink);
    manifest.missing = result.missing.clone();

    let mut refs = Vec::new();
    for c in song.channels.iter() {
        plugins_of_channel(c, &mut refs);
    }
    for t in song.mixer.iter() {
        plugins_of_mixer(t, &mut refs);
    }
    let mut seen = HashSet::new();
    for r in refs {
        if seen.insert(r.id.clone()) {
            if let Some(id) = portable_identity(r) {
                manifest.plugins.push(id);
            }
        }
    }
    manifest.stand_ins = song
        .channels
        .iter()
        .map(|c| c.stand_ins.len() as i32)
        .sum::<i32>()
        + song
            .mixer
            .iter()
            .map(|t| t.stand_ins.len() as i32)
            .sum::<i32>();

    let project_json = to_json(&packed);
    entries.push(NewEntry {
        name: "project.lynx".to_string(),
        data: project_json.into_bytes(),
    });
    let manifest_json = manifest_to_json(&manifest);
    entries.push(NewEntry {
        name: "manifest.json".to_string(),
        data: manifest_json.into_bytes(),
    });

    let archive = zip::write(&entries)?;
    safe_write::write_data(file, &archive)
        .map_err(|why| format!("could not write {}: {why}", file.display()))?;
    Ok(result)
}

/// Reads a package's manifest only (for the open dialog).
pub fn read_manifest(file: &Path) -> Result<Manifest, String> {
    let bytes =
        std::fs::read(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
    let reader = Reader::open(&bytes)?;
    let data = reader
        .extract_name("manifest.json", 16 * 1024 * 1024)
        .map_err(|_| "not a LYNX SHARE package (no manifest)".to_string())?;
    let text = String::from_utf8(data).map_err(|_| "could not read the package".to_string())?;
    manifest_from_json(&text)
}

fn is_safe_zip_entry(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    if name.as_bytes().get(1) == Some(&b':') {
        return false;
    }
    for part in name.split(['/', '\\']) {
        if part == ".." {
            return false;
        }
        if !part.is_empty() && part.trim_end_matches(['.', ' ']).is_empty() {
            return false;
        }
    }
    true
}

fn unique_folder(root: &Path, stem: &str) -> PathBuf {
    let base = legal_file_name(stem);
    let mut candidate = root.join(&base);
    if !candidate.exists() {
        return candidate;
    }
    let mut n = 2;
    loop {
        candidate = root.join(format!("{base}_{n}"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Extracts a `.lynxpack` into a new folder under `destination_root`, checks every medium
/// against its SHA-256 hash, loads the project and confines its paths.
pub fn open(
    file: &Path,
    destination_root: &Path,
    engine_files: Option<&Path>,
    load_song: impl FnOnce(&Path) -> Result<Song, String>,
    referenced_samples: impl FnOnce(&Song) -> Vec<String>,
    apply_relocations: impl FnOnce(&mut Song, &BTreeMap<String, String>),
    is_own_native: impl Fn(&str) -> bool,
    locate_native: impl Fn(&str) -> Option<String>,
    factory_data: Option<&Path>,
) -> Result<Opened, String> {
    let manifest = read_manifest(file)?;
    let bytes =
        std::fs::read(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
    let reader = Reader::open(&bytes)?;
    if !reader.entries().iter().any(|e| e.name == "project.lynx") {
        return Err("the package has no project".to_string());
    }
    for e in reader.entries() {
        if !is_safe_zip_entry(&e.name) {
            return Err("the package contains an unsafe path".to_string());
        }
    }

    std::fs::create_dir_all(destination_root)
        .map_err(|e| format!("could not create {}: {e}", destination_root.display()))?;
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "package".to_string());
    let folder = unique_folder(destination_root, &stem);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("could not create {}: {e}", folder.display()))?;

    for (index, e) in reader.entries().iter().enumerate() {
        if e.name.ends_with('/') || e.name.ends_with('\\') {
            continue;
        }
        let data = reader.extract(index, 512 * 1024 * 1024)?;
        let out_path = folder.join(&e.name);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
        }
        std::fs::write(&out_path, &data)
            .map_err(|err| format!("could not write {}: {err}", out_path.display()))?;
    }

    let mut project = folder.join("project.lynx");
    let target_name = if manifest.project_name.is_empty() {
        stem.as_str()
    } else {
        manifest.project_name.as_str()
    };
    let named = folder.join(format!("{}.lynx", legal_file_name(target_name)));
    if !named.exists() && std::fs::rename(&project, &named).is_ok() {
        project = named;
    }

    let mut corrupt = Vec::new();
    for m in &manifest.media {
        let f = folder.join(&m.entry);
        let f_str = f.to_string_lossy();
        if !inside_folder(&f_str, &folder)
            || !f.is_file()
            || format!("sha256-{}", hash_file(&f)) != m.id
        {
            corrupt.push(m.name.clone());
        }
    }

    let mut song = load_song(&project)?;
    let samples = referenced_samples(&song);
    confine(
        &mut song,
        &folder,
        engine_files,
        &samples,
        apply_relocations,
        is_own_native,
        locate_native,
        factory_data,
    );

    Ok(Opened {
        manifest,
        folder,
        project,
        song,
        corrupt,
    })
}

/// Resolves the plugins of a received song on this PC.
///
/// `find_by_identity` returns `Option<(local_id, local_version, same_format)>` for a portable
/// `PluginIdentity` (if `same_format` is false, `local_version` is used as the other format's
/// name for reporting, matching C++).
pub fn resolve_plugins(
    song: &mut Song,
    manifest: &Manifest,
    is_installed: impl Fn(&PluginRef) -> bool,
    find_by_identity: impl Fn(&PluginIdentity) -> Option<(String, String, bool)>,
    use_other_versions: bool,
) -> PluginReport {
    let mut report = PluginReport::default();
    let mut rewrite: HashMap<String, String> = HashMap::new();

    let push_unique = |list: &mut Vec<String>, item: String| {
        if !list.contains(&item) {
            list.push(item);
        }
    };

    for identity in &manifest.plugins {
        let probe = PluginRef {
            id: identity.r#ref.clone(),
            ..Default::default()
        };
        if is_installed(&probe) {
            push_unique(&mut report.found, identity.name.clone());
            continue;
        }
        let Some((local_id, local_version_or_format, same_format)) = find_by_identity(identity)
        else {
            push_unique(&mut report.missing, identity.name.clone());
            continue;
        };
        if !same_format {
            push_unique(
                &mut report.missing,
                format!("{} ({local_version_or_format})", identity.name),
            );
            continue;
        }
        if local_version_or_format != identity.version && !use_other_versions {
            push_unique(
                &mut report.other_version,
                format!("{} {} / {}", identity.name, identity.version, local_version_or_format),
            );
            continue;
        }
        rewrite.insert(identity.r#ref.clone(), local_id);
        push_unique(&mut report.found, identity.name.clone());
    }

    let fix = |r: &mut PluginRef| {
        if let Some(new_id) = rewrite.get(&r.id) {
            r.id = new_id.clone();
        }
    };

    fn walk_slot(slot: &mut EffectSlot, fix: &dyn Fn(&mut PluginRef)) {
        if slot.kind == EffectKind::Plugin {
            fix(&mut slot.plugin);
        }
        for b in slot.branches.iter_mut() {
            for child in &mut b.chain {
                walk_slot(child, fix);
            }
        }
        walk_doc(&mut slot.patcher, fix);
    }

    fn walk_doc(doc: &mut PatcherDoc, fix: &dyn Fn(&mut PluginRef)) {
        for n in doc.nodes.edit().iter_mut() {
            if n.generator {
                walk_channel(&mut n.channel, fix);
            } else {
                walk_slot(&mut n.effect, fix);
            }
        }
    }

    fn walk_channel(c: &mut ChannelDef, fix: &dyn Fn(&mut PluginRef)) {
        if c.instrument == InstrumentKind::Plugin {
            fix(&mut c.plugin);
        }
        walk_doc(&mut c.patcher, fix);
    }

    for c in song.channels.edit().iter_mut() {
        walk_channel(c, &fix);
    }
    for t in song.mixer.edit().iter_mut() {
        for s in t.effects.edit().iter_mut() {
            walk_slot(s, &fix);
        }
    }

    report
}

pub fn received_root(documents_folder: &Path) -> PathBuf {
    documents_folder.join("LYNX/Projects/Received")
}

pub fn stand_in_folder(
    project_file: Option<&Path>,
    song: &Song,
    documents_folder: &Path,
) -> PathBuf {
    if let Some(pf) = project_file.filter(|p| !p.as_os_str().is_empty()) {
        if let Some(parent) = pf.parent() {
            return parent.join("Stand-ins");
        }
    }
    let id = if song.project_id.is_empty() {
        "project"
    } else {
        song.project_id.as_str()
    };
    documents_folder.join("LYNX/Stand-ins").join(id)
}

pub fn session_media_folder(
    project_file: Option<&Path>,
    song: &Song,
    guest: &str,
    documents_folder: &Path,
) -> PathBuf {
    let name = legal_file_name(if guest.is_empty() { "Guest" } else { guest });
    if let Some(pf) = project_file.filter(|p| !p.as_os_str().is_empty()) {
        if let Some(parent) = pf.parent() {
            return parent.join("Session media").join(name);
        }
    }
    documents_folder
        .join("LYNX/Session media")
        .join(&song.project_id)
        .join(name)
}

/// Copies the part's media into `folder` (by hash: a file already there is reused) and points the
/// song at the copies.
pub fn adopt_media(
    song: &mut Song,
    folder: &Path,
    referenced_samples: &[String],
    apply_relocations: impl FnOnce(&mut Song, &BTreeMap<String, String>),
) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("could not create {}: {e}", folder.display()))?;
    let mut by_hash: HashMap<String, PathBuf> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let h = hash_file(&path);
                if !h.is_empty() {
                    by_hash.entry(h).or_insert(path);
                }
            }
        }
    }

    let mut relink = BTreeMap::new();
    for original in referenced_samples {
        let source = Path::new(original);
        if !source.is_absolute() || !source.is_file() || source.starts_with(folder) {
            continue;
        }
        let hash = hash_file(source);
        if let Some(existing) = by_hash.get(&hash) {
            relink.insert(original.clone(), existing.to_string_lossy().into_owned());
            continue;
        }
        let raw_stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = if raw_stem.len() == 64
            && raw_stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            format!("media {}", &raw_stem[..8])
        } else {
            raw_stem
        };
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let legal_stem = legal_file_name(&stem);
        let mut target = folder.join(format!("{legal_stem}{ext}"));
        let mut n = 2;
        while target.exists() {
            target = folder.join(format!("{legal_stem}_{n}{ext}"));
            n += 1;
        }
        std::fs::copy(source, &target)
            .map_err(|e| format!("could not copy {}: {e}", source.display()))?;
        by_hash.insert(hash, target.clone());
        relink.insert(original.clone(), target.to_string_lossy().into_owned());
    }
    if !relink.is_empty() {
        apply_relocations(song, &relink);
    }
    Ok(())
}

/// Returns a copy of `song` with stale frozen channels thawed for export, plus their indices.
pub fn fresh_for_export(
    song: &Song,
    timeline_kept: bool,
    is_stale: impl Fn(usize, &str, &Path) -> bool,
) -> (Song, Vec<usize>) {
    let mut stale = Vec::new();
    for (c, ch) in song.channels.iter().enumerate() {
        if !ch.freeze.on() {
            continue;
        }
        if !timeline_kept {
            stale.push(c);
            continue;
        }
        let Some(whole) = ch.freeze.stems.iter().find(|s| s.pattern == 0 && !s.r#loop) else {
            continue;
        };
        let path = Path::new(&whole.path);
        if !path.is_absolute() || !path.is_file() {
            continue;
        }
        if is_stale(c, &ch.freeze.source, path) {
            stale.push(c);
        }
    }
    if stale.is_empty() {
        return (song.clone(), stale);
    }
    let mut copy = song.clone();
    let channels = copy.channels.edit();
    for &c in &stale {
        channels[c].freeze = Default::default();
    }
    (copy, stale)
}

/// Collects the distinct third-party plugin IDs referenced by `song` (for testing/inspection).
pub fn referenced_plugin_ids(song: &Song) -> BTreeSet<String> {
    let mut refs = Vec::new();
    for c in song.channels.iter() {
        plugins_of_channel(c, &mut refs);
    }
    for t in song.mixer.iter() {
        plugins_of_mixer(t, &mut refs);
    }
    refs.into_iter().map(|r| r.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{FreezeState, MixerTrack};
    use lynx_core::song::session_ids::make as make_uid;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lynx_session_pack_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn manifest_round_trips_project_and_part() {
        let m = Manifest {
            part: false,
            lynx_version: "0.1.32".into(),
            project_name: "Beat".into(),
            project_id: "proj-1".into(),
            created: "2026-01-01T00:00:00Z".into(),
            from: SessionParticipant {
                tag: 1,
                name: "Ana".into(),
                colour: 0xFF11_2233,
                insert_first: 1,
                insert_count: 4,
                row_first: 0,
                row_count: 2,
                keep_full: false,
            },
            to: SessionParticipant {
                tag: 2,
                name: "Pedro".into(),
                colour: 0xFF44_5566,
                keep_full: true,
                ..Default::default()
            },
            media: vec![MediaEntry {
                id: "sha256-abcd".into(),
                name: "kick.wav".into(),
                size: 1234,
                entry: "media/abcd.wav".into(),
            }],
            plugins: vec![PluginIdentity {
                r#ref: "VST3-Serum".into(),
                name: "Serum".into(),
                format: "VST3".into(),
                manufacturer: "Xfer".into(),
                version: "1.3".into(),
                file: "Serum.vst3".into(),
                unique_id: 42,
                deprecated_uid: 0,
                instrument: true,
            }],
            missing: vec!["gone.wav".into()],
            stand_ins: 3,
        };
        let json = manifest_to_json(&m);
        let parsed = manifest_from_json(&json).unwrap();
        assert_eq!(parsed, m);

        let newer = r#"{"format":"lynxpack","version":999}"#;
        assert!(manifest_from_json(newer).is_err());
        assert!(manifest_from_json("{}").is_err());
    }

    #[test]
    fn plan_renders_and_apply_respect_ownership_and_installation() {
        let mut song = Song::default();
        song.session.participants = vec![SessionParticipant {
            tag: 2,
            name: "Pedro".into(),
            insert_first: 2,
            insert_count: 1,
            ..Default::default()
        }];

        let mut c0 = ChannelDef::default();
        c0.uid = make_uid(1, 1);
        c0.name = "Lead".into();
        c0.instrument = InstrumentKind::Plugin;
        c0.plugin = PluginRef {
            id: "VST3-A".into(),
            name: "SynthA".into(),
            ..Default::default()
        };
        let mut c1 = ChannelDef::default();
        c1.uid = make_uid(2, 1);
        c1.name = "Bass".into();
        c1.instrument = InstrumentKind::Plugin;
        c1.plugin = PluginRef {
            id: "VST3-B".into(),
            name: "SynthB".into(),
            ..Default::default()
        };
        *song.channels.edit() = vec![c0, c1];

        let mut m0 = MixerTrack::default();
        let m1 = MixerTrack::default();
        let mut m2 = MixerTrack::default();
        m2.name = "Vox".into();
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::Plugin;
        slot.plugin = PluginRef {
            id: "VST3-FX".into(),
            name: "Reverb".into(),
            ..Default::default()
        };
        m2.effects.edit().push(slot);
        m0.name = "Master".into();
        *song.mixer.edit() = vec![m0, m1, m2];

        let items = plan_renders(&song, |r| r.id != "VST3-A", |_, _| false, 2);
        assert_eq!(items.len(), 2);
        assert!(!items[0].insert && items[0].index == 1 && items[0].name == "Bass");
        assert!(items[1].insert && items[1].index == 2 && items[1].name == "Vox");

        apply(
            &mut song,
            &[
                Rendered {
                    insert: false,
                    uid: make_uid(2, 1),
                    index: 1,
                    stand_ins: vec![StandIn {
                        path: "/tmp/bass.wav".into(),
                        ..Default::default()
                    }],
                },
                Rendered {
                    insert: true,
                    uid: 0,
                    index: 2,
                    stand_ins: vec![StandIn {
                        path: "/tmp/vox.wav".into(),
                        ..Default::default()
                    }],
                },
            ],
        );
        assert_eq!(song.channels[1].stand_ins[0].path, "/tmp/bass.wav");
        assert_eq!(song.mixer[2].stand_ins[0].path, "/tmp/vox.wav");
    }

    #[test]
    fn inside_folder_rejects_traversal_and_dot_space_segments() {
        let root = Path::new("/tmp/pack");
        assert!(inside_folder("/tmp/pack/media/a.wav", root));
        assert!(!inside_folder("/tmp/pack/../secret.wav", root));
        assert!(!inside_folder("/tmp/pack/. ./secret.wav", root));
        assert!(!inside_folder("/tmp/pack/... /secret.wav", root));
        assert!(!inside_folder("relative/a.wav", root));
        assert!(!inside_folder("/tmp/other/a.wav", root));
    }

    #[test]
    fn write_open_confine_resolve_and_adopt_round_trip() {
        let dir = temp_dir("roundtrip");
        let src_dir = dir.join("src");
        let dest_root = dir.join("dest");
        std::fs::create_dir_all(&src_dir).unwrap();

        let kick = src_dir.join("kick.wav");
        std::fs::write(&kick, b"RIFFkickdata").unwrap();
        let missing_sample = src_dir.join("missing.wav");

        let mut song = Song::default();
        song.project_id = "p1".into();
        song.data_folder = "/Users/sender/Data".into();
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::Plugin;
        ch.plugin = PluginRef {
            id: "old-id".into(),
            name: "Serum".into(),
            ..Default::default()
        };
        ch.sample_path = kick.to_string_lossy().into_owned();
        ch.stand_ins.push(StandIn {
            path: "/Users/sender/evil.wav".into(),
            ..Default::default()
        });
        song.channels.edit().push(ch);
        let mut track = MixerTrack::default();
        track.record_to = "/Users/sender/rec.wav".into();
        song.mixer.edit().push(track);

        let pack_path = dir.join("test.lynxpack");
        let manifest = Manifest {
            project_name: "My Beat".into(),
            ..Default::default()
        };
        let samples = vec![
            kick.to_string_lossy().into_owned(),
            kick.to_string_lossy().into_owned(), // duplicate bytes
            missing_sample.to_string_lossy().into_owned(),
        ];

        let wr = write(
            &song,
            manifest,
            &samples,
            |s, relink| {
                if let Some(new_p) = relink.get(&s.channels[0].sample_path) {
                    s.channels.edit()[0].sample_path = new_p.clone();
                }
            },
            |r| {
                Some(PluginIdentity {
                    r#ref: r.id.clone(),
                    name: r.name.clone(),
                    format: "VST3".into(),
                    version: "1.0".into(),
                    instrument: true,
                    ..Default::default()
                })
            },
            |s| s.channels[0].sample_path.clone(),
            &pack_path,
        )
        .unwrap();
        assert_eq!(wr.media, 1);
        assert_eq!(wr.duplicates, 1);
        assert_eq!(wr.missing.len(), 1);

        let mut opened = open(
            &pack_path,
            &dest_root,
            None,
            |proj| {
                let rel = std::fs::read_to_string(proj).unwrap();
                let mut loaded = song.clone();
                loaded.channels.edit()[0].sample_path =
                    opened_path(&dest_root, proj, &rel);
                Ok(loaded)
            },
            |s| vec![s.channels[0].sample_path.clone()],
            |s, relink| {
                if let Some(new_p) = relink.get(&s.channels[0].sample_path) {
                    s.channels.edit()[0].sample_path = new_p.clone();
                }
            },
            |_| false,
            |_| None,
            None,
        )
        .unwrap();

        assert!(opened.corrupt.is_empty());
        assert!(opened.project.ends_with("My Beat.lynx"));
        assert!(opened.song.data_folder.is_empty());
        assert!(opened.song.mixer[0].record_to.is_empty());
        assert!(opened.song.channels[0].stand_ins[0]
            .path
            .contains("missing"));

        let report = resolve_plugins(
            &mut opened.song,
            &opened.manifest,
            |_| false,
            |id| {
                if id.name == "Serum" {
                    Some(("new-local-id".into(), "1.0".into(), true))
                } else {
                    None
                }
            },
            false,
        );
        assert_eq!(report.found, vec!["Serum"]);
        assert_eq!(opened.song.channels[0].plugin.id, "new-local-id");

        let adopt_dir = dir.join("adopted");
        let refs = vec![opened.song.channels[0].sample_path.clone()];
        adopt_media(&mut opened.song, &adopt_dir, &refs, |s, relink| {
            if let Some(new_p) = relink.get(&s.channels[0].sample_path) {
                s.channels.edit()[0].sample_path = new_p.clone();
            }
        })
        .unwrap();
        assert!(opened.song.channels[0]
            .sample_path
            .starts_with(&*adopt_dir.to_string_lossy()));
        assert!(Path::new(&opened.song.channels[0].sample_path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("media "));

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn opened_path(_dest_root: &Path, proj: &Path, rel: &str) -> String {
        proj.parent().unwrap().join(rel).to_string_lossy().into_owned()
    }

    #[test]
    fn ticks_paths_and_sound_end() {
        let mut song = Song::default();
        song.bpm = 120.0;
        assert_eq!(ticks_to_seconds(&song, 960), 0.5);
        assert_eq!(ticks_to_seconds(&song, 0), 0.0);
        song.bpm = 0.0; // never below 1 bpm
        assert_eq!(ticks_to_seconds(&song, 960), 60.0);

        assert_eq!(file_of("/music/a.wav"), Some(PathBuf::from("/music/a.wav")));
        assert_eq!(file_of("a.wav"), None);
        assert_eq!(file_of(""), None);
        assert!(same_path(Path::new("/Music/A.WAV"), Path::new("/music/a.wav")));
        assert!(!same_path(Path::new("a.wav"), Path::new("b.wav")));
        assert!(!same_path(Path::new("a.wav"), Path::new("a.wav2")));

        // the last sample above −100 dB in [from, to), plus one
        let l = [0.0f32, 0.0, 0.5, 0.0, 0.0, 0.0];
        let r = [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(sound_end(&[&l[..], &r[..]], 0, 6), 3);
        assert_eq!(sound_end(&[&l[..], &r[..]], 3, 6), 3);
        assert_eq!(sound_end(&[&l[..], &r[..]], 0, 2), 0);
        // a quieter channel still counts, and `to` is capped at the buffer
        let quiet = [0.0f32, 0.0, 0.0, 0.0, 0.5, 0.0];
        assert_eq!(sound_end(&[&l[..], &quiet[..]], 0, 99), 5);
        assert_eq!(sound_end(&[&l[..]], 0, 99), 3);
    }

    #[test]
    fn fresh_for_export_thaws_stale_or_non_timeline() {
        let dir = temp_dir("freeze");
        let stem = dir.join("stem.wav");
        std::fs::write(&stem, b"wav").unwrap();

        let mut song = Song::default();
        let mut c0 = ChannelDef::default();
        c0.freeze = FreezeState {
            stems: vec![StandIn {
                pattern: 0,
                r#loop: false,
                path: stem.to_string_lossy().into_owned(),
                ..Default::default()
            }],
            source: "hash1".into(),
            insert: 0,
            levels: false,
        };
        song.channels.edit().push(c0);

        let (kept, thawed) = fresh_for_export(&song, true, |_, _, _| false);
        assert!(thawed.is_empty());
        assert!(kept.channels[0].freeze.on());

        let (stale, thawed) = fresh_for_export(&song, true, |_, _, _| true);
        assert_eq!(thawed, vec![0]);
        assert!(!stale.channels[0].freeze.on());

        let (non_tl, thawed) = fresh_for_export(&song, false, |_, _, _| false);
        assert_eq!(thawed, vec![0]);
        assert!(!non_tl.channels[0].freeze.on());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_wire_form_keeps_the_project_flags() {
        // the field names and defaults of the C++ manifestToJson / manifestFromJson
        let m = Manifest {
            part: true,
            from: SessionParticipant {
                tag: 2,
                name: "Ana".into(),
                colour: 0xFF33_66FF,
                insert_first: 6,
                insert_count: 20,
                row_first: 1,
                row_count: 16,
                keep_full: true,
            },
            missing: vec!["gone.wav".into()],
            stand_ins: 2,
            ..Default::default()
        };
        let text = manifest_to_json(&m);
        assert!(text.contains(r#""kind":"part""#));
        assert!(!text.contains(r#""to""#));
        assert!(text.contains(r#""colour":"3366ff""#));
        assert!(text.contains(r#""inserts":[6,20]"#));
        assert!(text.contains(r#""rows":[1,16]"#));
        assert!(text.contains(r#""missing":["gone.wav"]"#));
        assert!(text.contains(r#""standIns":2"#));
        assert_eq!(manifest_from_json(&text).unwrap(), m);

        // a project keeps `to`; `missing` is left out when empty and defaults on read
        let project = Manifest { part: false, ..Default::default() };
        assert!(manifest_to_json(&project).contains(r#""kind":"project""#));
        assert!(manifest_to_json(&project).contains(r#""to""#));
        assert!(!manifest_to_json(&project).contains(r#""missing""#));
        assert_eq!(manifest_from_json(r#"{"format":"lynxpack"}"#).unwrap(), project);
        assert!(manifest_from_json(r#"{"format":"other"}"#).is_err());
    }

    #[test]
    fn package_entries_stay_inside_the_folder() {
        for good in ["project.lynx", "media/ab.wav", "folder/sub/x", "a..b/c"] {
            assert!(is_safe_zip_entry(good), "{good}");
        }
        for bad in ["", "/abs", "\\abs", "C:/x", "a/../b", "..", "a/./", "a/... /b", "a\\..\\b"] {
            assert!(!is_safe_zip_entry(bad), "{bad:?}");
        }
    }

    #[test]
    fn media_folders_follow_the_project_and_guest() {
        let docs = Path::new("/home/u/Documents");
        let mut song = Song::default();
        song.project_id = "pid".into();
        assert_eq!(received_root(docs), docs.join("LYNX/Projects/Received"));

        let project = Path::new("/music/song.lynx");
        assert_eq!(stand_in_folder(Some(project), &song, docs), Path::new("/music/Stand-ins"));
        assert_eq!(stand_in_folder(None, &song, docs), docs.join("LYNX/Stand-ins/pid"));
        song.project_id.clear();
        assert_eq!(stand_in_folder(None, &song, docs), docs.join("LYNX/Stand-ins/project"));

        song.project_id = "pid".into();
        assert_eq!(
            session_media_folder(Some(project), &song, "", docs),
            Path::new("/music/Session media/Guest")
        );
        assert_eq!(
            session_media_folder(None, &song, "Ana", docs),
            docs.join("LYNX/Session media/pid/Ana")
        );
        // a name a filesystem accepts
        assert_eq!(
            session_media_folder(None, &song, "a/b", docs),
            docs.join("LYNX/Session media/pid/a_b")
        );
    }

    /// A stand-in project serializer: every mini-song field the two hashes read, in order.
    /// (The real `ProjectFile::toJson` lives in lynx-app; the hashes' own suffixes are real.)
    fn fake_json(song: &Song) -> String {
        let mut s = format!(
            "bpm{}|bar{}|unit{}|swing{}|pitch{}|mode{:?}|cur{}|next{}",
            song.bpm, song.beats_per_bar, song.beat_unit, song.swing, song.master_pitch, song.mode,
            song.current_pattern, song.next_uid
        );
        for c in song.channels.iter() {
            s.push_str(&format!(
                "|ch{:?},{},{},{},{},{},{},{},{},st{}",
                c.instrument, c.volume, c.pan, c.mixer_track, c.muted, c.group, c.uid, c.name,
                c.colour, c.plugin.state.size()
            ));
        }
        for p in &song.patterns {
            s.push_str(&format!("|pat len{} loop{} {:?}", p.length_ticks, p.loop_on, p.loop_mode));
            for n in p.notes.iter() {
                s.push_str(&format!(" n{}:{}@{}", n.channel, n.key, n.start));
            }
            for l in &p.channel_loops {
                s.push_str(&format!(" cl{}:{}", l.channel, l.setting));
            }
            for e in &p.events {
                s.push_str(&format!(" ev{:?}:{}:{}", e.target.kind, e.target.index, e.target.param));
            }
        }
        for a in song.automations.iter() {
            s.push_str(&format!("|auto{:?}:{}:{}:{}", a.target.kind, a.target.index, a.target.param, a.uid));
        }
        for c in song.playlist.iter() {
            s.push_str(&format!(
                "|clip{:?} p{} a{} t{} @{}{} m{} g{}",
                c.kind, c.pattern, c.automation, c.track, c.start, c.length, c.muted, c.groove
            ));
        }
        s.push_str(&format!("|grooves{}", song.grooves.grooves.len()));
        for t in song.mixer.iter() {
            s.push_str(&format!("|mix blend{} fx", t.chain_blend));
            for e in t.effects.iter() {
                s.push_str(&format!(" {:?}/{}", e.kind, e.plugin.state.size()));
            }
            s.push_str(&format!(" si{}", t.stand_ins.len()));
        }
        s
    }

    fn hash_song() -> Song {
        use lynx_core::song::{Clip, Note};
        let mut song = Song::default();
        let mut c0 = ChannelDef::default();
        c0.name = "Lead".into();
        c0.volume = 0.55;
        c0.pan = -0.35;
        c0.plugin.state = "state-bytes".into();
        let mut c1 = ChannelDef::default();
        c1.name = "Other".into();
        c1.plugin.state = "other-data".into();
        song.channels = CowVector::from_vec(vec![c0, c1]);
        let mut p = Pattern::default();
        p.notes.push(Note { start: 0, length: 10, channel: 0, key: 48, ..Default::default() });
        p.notes.push(Note { start: 0, length: 10, channel: 1, key: 50, ..Default::default() });
        song.patterns = vec![p];
        song.mixer = CowVector::from_vec(Song::default_mixer(2));
        song.playlist = CowVector::from_vec(vec![Clip {
            pattern: 0,
            track: 0,
            start: 0,
            length: 100,
            ..Default::default()
        }]);
        song
    }

    #[test]
    fn source_hash_distinguishes_pattern_and_timeline_stems() {
        let song = hash_song();
        let stem = source_hash(&song, false, 0, 0, 48000.0, &fake_json);
        assert_eq!(stem.len(), 64);
        assert_eq!(stem, source_hash(&song, false, 0, 0, 48000.0, &fake_json));
        assert_ne!(stem, source_hash(&song, false, 1, 0, 48000.0, &fake_json));
        assert_ne!(stem, source_hash(&song, true, 0, 0, 48000.0, &fake_json));
        assert_ne!(stem, source_hash(&song, false, 0, -1, 48000.0, &fake_json));
        assert_ne!(stem, source_hash(&song, false, 0, 0, 44100.0, &fake_json));
        // pattern stem: the channel's live level/name do not count, its notes and the tempo do
        let mut moved = song.clone();
        moved.channels.edit()[0].volume = 0.9;
        moved.channels.edit()[0].name = "Renamed".into();
        assert_eq!(stem, source_hash(&moved, false, 0, 0, 48000.0, &fake_json));
        let mut noted = song.clone();
        noted.patterns[0].notes.edit()[0].key = 49;
        assert_ne!(stem, source_hash(&noted, false, 0, 0, 48000.0, &fake_json));
        let mut other_note = song.clone();
        other_note.patterns[0].notes.edit()[1].key = 51;
        assert_eq!(stem, source_hash(&other_note, false, 0, 0, 48000.0, &fake_json));
        let mut tempo = song.clone();
        tempo.bpm = 131.0;
        assert_ne!(stem, source_hash(&tempo, false, 0, 0, 48000.0, &fake_json));
    }

    #[test]
    fn freeze_source_levels_and_live_levels_match_the_cpp_checks() {
        let no_track_verdict = |_: &Song, _: i32| -> Option<String> { None };
        // plain channel (Stab190rpCheck.inc): volume/pan apply live, so they are not part of its freeze
        let song = hash_song();
        let plain = freeze_source(&song, 1, 48000.0, 0, &fake_json, &no_track_verdict);
        assert!(!plain.is_empty());
        let mut moved = song.clone();
        moved.channels.edit()[1].volume = 0.2;
        moved.channels.edit()[1].pan = 0.7;
        assert_eq!(plain, freeze_source(&moved, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        // ...but its notes and the sample rate are part of it
        let mut noted = song.clone();
        noted.patterns[0].notes.edit()[1].key = 55;
        assert_ne!(plain, freeze_source(&noted, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        assert_ne!(plain, freeze_source(&song, 1, 44100.0, 0, &fake_json, &no_track_verdict));
        // the other channel's note is not part of this channel's freeze
        let mut other = song.clone();
        other.patterns[0].notes.edit()[0].key = 60;
        assert_eq!(plain, freeze_source(&other, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        // name/colour/icon are cleared; the plugin state counts by size only
        let mut dressed = song.clone();
        dressed.channels.edit()[1].name = "New".into();
        dressed.channels.edit()[1].colour = 0xFF00_00FF;
        dressed.channels.edit()[1].icon = 7;
        assert_eq!(plain, freeze_source(&dressed, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        let mut restated = song.clone();
        restated.channels.edit()[1].plugin.state = "OTHER-DATA".into(); // same size, new bytes
        assert_eq!(plain, freeze_source(&restated, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        let mut resized = song.clone();
        resized.channels.edit()[1].plugin.state = "other-data!".into();
        assert_ne!(plain, freeze_source(&resized, 1, 48000.0, 0, &fake_json, &no_track_verdict));
        assert_eq!(freeze_source(&song, 9, 48000.0, 0, &fake_json, &no_track_verdict), "");
        assert_eq!(freeze_source(&song, -1, 48000.0, 0, &fake_json, &no_track_verdict), "");
        // Harmless (Stab190rpCheck.inc channel 0): a levels freeze holds volume/pan in the stems,
        // so moving them puts the freeze out of date
        let mut harmless = hash_song();
        harmless.channels.edit()[0].instrument = InstrumentKind::Harmless;
        let fresh = freeze_source(&harmless, 0, 48000.0, 0, &fake_json, &no_track_verdict);
        let mut frozen = harmless.clone();
        frozen.channels.edit()[0].freeze.levels = true;
        assert_eq!(fresh, freeze_source(&frozen, 0, 48000.0, -1, &fake_json, &no_track_verdict));
        let mut moved = harmless.clone();
        moved.channels.edit()[0].volume = 0.7;
        assert_ne!(fresh, freeze_source(&moved, 0, 48000.0, 0, &fake_json, &no_track_verdict));
        let mut panned = harmless.clone();
        panned.channels.edit()[0].pan = 0.2;
        assert_ne!(fresh, freeze_source(&panned, 0, 48000.0, 0, &fake_json, &no_track_verdict));
    }

    #[test]
    fn freeze_source_track_freeze_counts_the_insert_effects_and_holds() {
        use lynx_core::song::{EffectSlot, MixerTrack};
        let no_track_verdict = |_: &Song, _: i32| -> Option<String> { None };
        let mut song = hash_song();
        song.channels.edit()[0].mixer_track = 1;
        let mut fx = EffectSlot::default();
        fx.kind = EffectKind::Plugin;
        fx.plugin.state = "fx-state".into();
        song.mixer.edit()[1] = MixerTrack { effects: CowVector::from_vec(vec![fx]), ..Default::default() };
        let holds = freeze_source(&song, 0, 48000.0, 1, &fake_json, &no_track_verdict);
        assert!(!holds.is_empty());
        // the channel moved off the insert: "moved" changes the source, and the verdict is not asked
        let mut moved = song.clone();
        moved.channels.edit()[0].mixer_track = 2;
        let asked = std::sync::atomic::AtomicBool::new(false);
        let guarded = |_: &Song, _: i32| {
            asked.store(true, std::sync::atomic::Ordering::SeqCst);
            Some("taken".to_string())
        };
        assert_ne!(holds, freeze_source(&moved, 0, 48000.0, 1, &fake_json, &guarded));
        assert!(!asked.load(std::sync::atomic::Ordering::SeqCst));
        // still on the insert, but the freeze no longer holds: the verdict counts
        let refused = |_: &Song, _: i32| Some("taken".to_string());
        assert_ne!(holds, freeze_source(&song, 0, 48000.0, 1, &fake_json, &refused));
        // the insert effect's state counts by size only; a track volume move counts
        let mut restated = song.clone();
        restated.mixer.edit()[1].effects.edit()[0].plugin.state = "FX-STATE".into();
        assert_eq!(holds, freeze_source(&restated, 0, 48000.0, 1, &fake_json, &no_track_verdict));
        let mut resized = song.clone();
        resized.mixer.edit()[1].effects.edit()[0].plugin.state = "fx-state!".into();
        assert_ne!(holds, freeze_source(&resized, 0, 48000.0, 1, &fake_json, &no_track_verdict));
        let mut levelled = song.clone();
        levelled.channels.edit()[0].volume = 0.7;
        assert_ne!(holds, freeze_source(&levelled, 0, 48000.0, 1, &fake_json, &no_track_verdict));
    }

    #[test]
    fn file_hash_matches_its_bytes() {
        let dir = temp_dir("hash");
        let file = dir.join("a.bin");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(hash_file(&file), crate::remote_auth::sha256_hex(b"abc"));
        assert_eq!(hash_file(&dir.join("missing")), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

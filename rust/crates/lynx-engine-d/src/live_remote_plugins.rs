//! Remote plugins on the live-session manager. Port of the pure parts of
//! `src/engine/LiveRemotePlugins.cpp` (and the `HostedState` enum of `LiveSessions.h`):
//! the `shared` / `rbusy` wire messages, sharing a plugin, who is told what, a guest's
//! busy set, admitting a guest's proposal, the host's renders for other people's parts,
//! a guest's view of a hosted plugin (`hosted_state`), and the value snapping / pushing
//! the host does with its running instances.
//!
//! Boundary: the running plugin instances (`runningAt`, the host's editor window), the
//! engine's song editing, `describeForSharing` (here the `describe` closure) and the
//! message transport (`live_link` / `live_sessions`) stay outside, as in the other
//! live modules. `needs_timeline` and the stem `source_hash` are closures for the same
//! reason: `standins::needsTimeline` and `sessionpack::sourceHash` are not in this crate's
//! dependencies.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Note, PluginRef, Song, StandIn};

use crate::json::Json;
use crate::live_session::{owner_of, Key, Kind, Patch};
use crate::remote_plugins::{self, Limiter, Param, Place, Shared};

/// The live stand-ins' rate (`stemRate` in LiveRemotePlugins.cpp).
pub const STEM_RATE: f64 = 44100.0;
/// How often the host looks at its running hosted instances (`hostedTickMs`).
pub const HOSTED_TICK_MS: i64 = 250;
/// A value read back from the plugin within this of the song's is the song's (`sameValue`).
pub const SAME_VALUE: f32 = 0.002;
/// The most parts in one `rbusy` list (`keysFromVar`).
pub const MAX_BUSY_KEYS: usize = 4096;

// --- the wire messages --------------------------------------------------------------------------------------------------

fn trunc_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `juce::var::toString` for the shapes the wire carries (a missing / void value is "").
fn var_text(v: Option<&Json>) -> String {
    match v {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Number(n)) => Json::Number(*n).to_text(),
        Some(Json::Bool(b)) => if *b { "true" } else { "false" }.into(),
        _ => String::new(),
    }
}

fn var_f64(v: Option<&Json>) -> f64 {
    match v {
        Some(Json::Number(n)) => *n,
        Some(Json::Bool(b)) => if *b { 1.0 } else { 0.0 },
        _ => 0.0,
    }
}

fn var_i32(v: Option<&Json>) -> i32 {
    var_f64(v) as i32
}

fn var_bool(v: Option<&Json>) -> bool {
    match v {
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => *n != 0.0,
        Some(Json::String(s)) => !s.is_empty(),
        _ => false,
    }
}

/// `sharedToVar`: what the host shares, as the `plugins` array of a `shared` message.
pub fn shared_to_value(list: &[Shared]) -> Json {
    let mut plugins = Vec::with_capacity(list.len());
    for s in list {
        let mut params = Vec::with_capacity(s.params.len());
        for p in &s.params {
            let mut row = vec![
                Json::Number(p.index as f64),
                Json::String(p.name.clone()),
                Json::String(p.unit.clone()),
                Json::String(p.low.clone()),
                Json::String(p.high.clone()),
                Json::Number(p.def as f64),
                Json::Number(p.steps as f64),
            ];
            row.push(Json::Array(p.step_names.iter().map(|n| Json::String(n.clone())).collect()));
            params.push(Json::Array(row));
        }
        let mut o = Json::Object(Vec::new());
        o.set("id", Json::String(s.id.clone()));
        o.set("name", Json::String(s.name.clone()));
        o.set("vendor", Json::String(s.vendor.clone()));
        o.set("format", Json::String(s.format.clone()));
        o.set("instrument", Json::Bool(s.instrument));
        o.set("params", Json::Array(params));
        plugins.push(o);
    }
    Json::Array(plugins)
}

/// `sharedFromVar`: a `shared` message's list, cut to the wire limits, then `clean`ed.
pub fn shared_from_value(v: &Json) -> Vec<Shared> {
    let mut out: Vec<Shared> = Vec::new();
    let Some(plugins) = v.as_array() else { return out };
    for o in plugins {
        if out.len() >= remote_plugins::MAX_SHARED {
            break;
        }
        let mut s = Shared {
            id: trunc_chars(&var_text(o.get("id")), 512),
            name: trunc_chars(&var_text(o.get("name")), 128),
            vendor: trunc_chars(&var_text(o.get("vendor")), 128),
            format: trunc_chars(&var_text(o.get("format")), 16),
            instrument: var_bool(o.get("instrument")),
            params: Vec::new(),
        };
        if let Some(params) = o.get("params").and_then(|p| p.as_array()) {
            for row in params {
                let Some(r) = row.as_array() else { continue };
                if r.len() < 8 || s.params.len() >= remote_plugins::MAX_PARAMS {
                    continue;
                }
                let names = |i: usize| var_text(Some(&r[i]));
                let mut p = Param {
                    index: var_i32(Some(&r[0])),
                    name: trunc_chars(&names(1), 128),
                    unit: trunc_chars(&names(2), 32),
                    low: trunc_chars(&names(3), 64),
                    high: trunc_chars(&names(4), 64),
                    def: var_f64(Some(&r[5])) as f32,
                    steps: var_i32(Some(&r[6])),
                    step_names: Vec::new(),
                };
                if let Some(ns) = r[7].as_array() {
                    for n in ns.iter().take(remote_plugins::MAX_STEPS as usize) {
                        p.step_names.push(trunc_chars(&var_text(Some(n)), 64));
                    }
                }
                s.params.push(p);
            }
        }
        out.push(s);
    }
    remote_plugins::clean(&mut out);
    out
}

/// `keysToVar`.
pub fn keys_to_value(keys: &BTreeSet<Key>) -> Json {
    Json::Array(keys.iter().map(|k| Json::String(k.to_wire())).collect())
}

/// `keysFromVar`: only channels and inserts, at most `MAX_BUSY_KEYS` distinct parts.
pub fn keys_from_value(v: &Json) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    if let Some(items) = v.as_array() {
        for item in items {
            if out.len() >= MAX_BUSY_KEYS {
                break;
            }
            if let Some(k) = Key::from_wire(&var_text(Some(item)))
                && matches!(k.kind, Kind::Channel | Kind::Insert)
            {
                out.insert(k);
            }
        }
    }
    out
}

// --- the host: sharing --------------------------------------------------------------------------------------------------

/// What `sharePlugin` did (the caller sends and clears caches on a change).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareOutcome {
    Added,
    Removed,
    Unchanged,
}

/// `sharePlugin`, minus the plugin host: `describe` is `describeForSharing` (its `Err` is
/// the host's why-text). Errors are the C++ messages, verbatim.
pub fn share_plugin(
    shared: &mut Vec<Shared>,
    plugin_id: &str,
    on: bool,
    host_active: bool,
    describe: &dyn Fn(&str) -> Result<Shared, String>,
) -> Result<ShareOutcome, String> {
    if !host_active {
        return Err("Only the host of a live session can share plugins.".into());
    }
    let at = shared.iter().position(|s| s.id == plugin_id);
    if !on {
        return match at {
            None => Ok(ShareOutcome::Unchanged),
            Some(at) => {
                shared.remove(at);
                Ok(ShareOutcome::Removed)
            }
        };
    }
    if at.is_some() {
        return Ok(ShareOutcome::Unchanged);
    }
    if shared.len() >= remote_plugins::MAX_SHARED {
        return Err(format!("You can share up to {} plugins at once.", remote_plugins::MAX_SHARED));
    }
    let described = describe(plugin_id)?;
    shared.push(described);
    Ok(ShareOutcome::Added)
}

/// `sendShared`: the messages to send, as (peer, message). `to` 0 = every guest; a
/// listener gets the empty list. A lone `to` also gets the `rbusy` update when the host
/// is rendering somebody's part.
pub fn shared_messages(
    peers: &[(i32, bool, bool)],
    to: i32,
    shared: &[Shared],
    hosted_busy: &BTreeSet<Key>,
) -> Vec<(i32, Json)> {
    let mut out = Vec::new();
    for &(peer, accepted, listener) in peers {
        if !accepted || (to != 0 && peer != to) {
            continue;
        }
        let mut m = Json::Object(Vec::new());
        m.set("t", Json::String("shared".into()));
        m.set(
            "plugins",
            if listener { Json::Array(Vec::new()) } else { shared_to_value(shared) },
        );
        out.push((peer, m));
    }
    if to != 0 && !hosted_busy.is_empty() {
        let mut m = Json::Object(Vec::new());
        m.set("t", Json::String("rbusy".into()));
        m.set("keys", keys_to_value(hosted_busy));
        out.push((to, m));
    }
    out
}

/// `setHostedBusy`'s filter: only parts rendered for someone else are news to them.
pub fn filtered_hosted_busy(keys: BTreeSet<Key>, song: &Song, me: u32) -> BTreeSet<Key> {
    keys.into_iter().filter(|k| owner_of(*k, song) != me).collect()
}

/// `mayUseSharedPlugins` (LiveSessions.h).
pub fn may_use_shared_plugins(host: bool, live: bool, listener: bool, shared_empty: bool) -> bool {
    !host && live && !listener && !shared_empty
}

/// `playedByName` (minus the people list: `name_of` answers for a tag, "" for none).
pub fn played_by_name(active: bool, played_by: u32, me: u32, name_of: &dyn Fn(u32) -> String) -> String {
    if !active || played_by == 0 || played_by == me {
        String::new()
    } else {
        name_of(played_by)
    }
}

/// `admitHosted`: no state and only clean values for hosted plugins, then the rate limit.
/// False = over the limit (the caller counts the refusal).
pub fn admit_hosted(tag: u32, patch: &mut Patch, confirmed: &Song, limiter: &mut Limiter, now_ms: f64) -> bool {
    remote_plugins::sanitize(&mut patch.carrier, lynx_core::song::project::session::HOST_TAG);
    let edits = remote_plugins::value_edits(confirmed, patch);
    limiter.allow(tag, now_ms, edits)
}

/// `addHostedRenders`: append the parts this host renders for their owners (no repeats).
pub fn add_hosted_renders(
    keys: &mut Vec<Key>,
    song: &Song,
    all_need: &BTreeSet<Key>,
    me: u32,
    shared: &[Shared],
    missing: &dyn Fn(&PluginRef) -> bool,
) {
    if shared.is_empty() {
        return;
    }
    for k in remote_plugins::to_render(song, all_need, me, missing, &|id| {
        remote_plugins::find(shared, id).is_some()
    }) {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
}

// --- a guest: what the host says ----------------------------------------------------------------------------------------

/// `handleRemotePlugins`: `Some(changed)` when the message was handled (the cache clear
/// and the change notification happen on a change for `shared`, always for `rbusy`).
pub fn handle_remote_plugins(
    host: bool,
    kind: &str,
    message: &Json,
    shared: &mut Vec<Shared>,
    hosted_busy: &mut BTreeSet<Key>,
) -> Option<bool> {
    if host {
        return None;
    }
    match kind {
        "shared" => {
            let list = shared_from_value(message.get("plugins").unwrap_or(&Json::Null));
            let changed = list != *shared;
            if changed {
                *shared = list;
            }
            Some(changed)
        }
        "rbusy" => {
            *hosted_busy = keys_from_value(message.get("keys").unwrap_or(&Json::Null));
            Some(true)
        }
        _ => None,
    }
}

// --- a guest's view of a hosted plugin ----------------------------------------------------------------------------------

/// `HostedState` (LiveSessions.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostedState {
    /// Not a plugin played by someone else's computer.
    None,
    /// Nothing to render yet.
    NoNotes,
    /// The host is rendering it (or about to): the last render plays meanwhile.
    Updating,
    UpToDate,
    /// The host's connection dropped: the last render plays.
    HostAway,
    /// The host stopped sharing the plugin: the last render plays.
    NotShared,
}

/// The index of the channel with `uid` (never 0), or `None` (`channelOf`).
pub fn channel_of(song: &Song, uid: u64) -> Option<usize> {
    if uid == 0 {
        return None;
    }
    song.channels.iter().position(|c| c.uid == uid)
}

/// `standins::find(list, patternUid, loop)`: the stem for a pattern (0 = the timeline stem).
pub fn find_stem<'a>(list: &'a [StandIn], pattern_uid: u64, loop_pass: bool) -> Option<&'a StandIn> {
    list.iter().find(|s| s.pattern == pattern_uid && s.r#loop == loop_pass)
}

/// `hostedState`, without the stamp cache. `needs_timeline` is `standins::needsTimeline`;
/// `source_hash(song, channel, pattern)` is `sessionpack::sourceHash(.., STEM_RATE)`.
pub fn hosted_state(
    song: &Song,
    place: Place,
    shared: &[Shared],
    hosted_busy: &BTreeSet<Key>,
    active: bool,
    live: bool,
    needs_timeline: &dyn Fn(&Song, usize) -> bool,
    source_hash: &dyn Fn(&Song, usize, usize) -> String,
) -> HostedState {
    let Some(reference) = remote_plugins::ref_at(song, place) else { return HostedState::None };
    if reference.played_by == 0 || !active {
        return HostedState::None;
    }
    if !live {
        return HostedState::HostAway;
    }
    if remote_plugins::find(shared, &reference.id).is_none() {
        return HostedState::NotShared;
    }
    if hosted_busy.contains(&place.part) {
        return HostedState::Updating;
    }
    compute_hosted_state(song, place, needs_timeline, source_hash)
}

fn compute_hosted_state(
    song: &Song,
    place: Place,
    needs_timeline: &dyn Fn(&Song, usize) -> bool,
    source_hash: &dyn Fn(&Song, usize, usize) -> String,
) -> HostedState {
    if place.slot >= 0 {
        // an insert's stem depends on everything that plays into it
        let stems: &[StandIn] = (place.part.a as usize)
            .lt(&song.mixer.size())
            .then(|| song.mixer[place.part.a as usize].stand_ins.as_slice())
            .unwrap_or(&[]);
        return if find_stem(stems, 0, false).is_some() { HostedState::UpToDate } else { HostedState::Updating };
    }
    let Some(c) = channel_of(song, place.part.a) else { return HostedState::UpToDate };
    let channel = &song.channels[c];
    let has_notes = |p: &Pattern| p.notes.iter().any(|n| n.channel == c as i32);
    if !song.patterns.iter().any(has_notes) {
        return HostedState::NoNotes;
    }
    if needs_timeline(song, c) {
        return if find_stem(&channel.stand_ins, 0, false).is_some() {
            HostedState::UpToDate
        } else {
            HostedState::Updating
        };
    }
    // every computer computes the same hash from the same wire state
    for (p, pattern) in song.patterns.iter().enumerate() {
        if !has_notes(pattern) {
            continue;
        }
        match find_stem(&channel.stand_ins, pattern.uid, false) {
            Some(stem) if stem.source_hash == source_hash(song, c, p) => {}
            _ => return HostedState::Updating,
        }
    }
    HostedState::UpToDate
}

/// `hostedStateCache`: the computed state per place, valid for one song stamp.
#[derive(Debug, Default)]
pub struct HostedStateCache {
    entries: BTreeMap<Place, (u64, HostedState)>,
}

impl HostedStateCache {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn get(&self, place: Place, stamp: u64) -> Option<HostedState> {
        self.entries.get(&place).filter(|(s, _)| *s == stamp).map(|(_, state)| *state)
    }

    pub fn put(&mut self, place: Place, stamp: u64, state: HostedState) {
        self.entries.insert(place, (stamp, state));
    }
}

/// `hostedState` with its cache (the cache is consulted after the busy check, as in the C++).
#[allow(clippy::too_many_arguments)]
pub fn hosted_state_cached(
    cache: &mut HostedStateCache,
    stamp: u64,
    song: &Song,
    place: Place,
    shared: &[Shared],
    hosted_busy: &BTreeSet<Key>,
    active: bool,
    live: bool,
    needs_timeline: &dyn Fn(&Song, usize) -> bool,
    source_hash: &dyn Fn(&Song, usize, usize) -> String,
) -> HostedState {
    let Some(reference) = remote_plugins::ref_at(song, place) else { return HostedState::None };
    if reference.played_by == 0 || !active {
        return HostedState::None;
    }
    if !live {
        return HostedState::HostAway;
    }
    if remote_plugins::find(shared, &reference.id).is_none() {
        return HostedState::NotShared;
    }
    if hosted_busy.contains(&place.part) {
        return HostedState::Updating;
    }
    if let Some(cached) = cache.get(place, stamp) {
        return cached;
    }
    let state = compute_hosted_state(song, place, needs_timeline, source_hash);
    cache.put(place, stamp, state);
    state
}

// --- the host: the running instances (the value rules) ------------------------------------------------------------------

/// `captureHostedValuesAt`'s snapping: a value the plugin rounded a little is still the
/// one the song has (within `SAME_VALUE` of what the reference had).
pub fn captured_values(read: &[(i32, f32)], reference: &PluginRef) -> Vec<(i32, f32)> {
    read.iter()
        .map(|&(index, mut value)| {
            let had = remote_plugins::value_of(reference, index, -1.0);
            if had >= 0.0 && (had - value).abs() < SAME_VALUE {
                value = had;
            }
            (index, value)
        })
        .collect()
}

/// `hostedTick`'s push: nothing when the instance already has the song's values; else the
/// values that changed since the last look (and exist in the plugin).
pub fn values_to_push(pushed: &[(i32, f32)], values: &[(i32, f32)], param_count: i32) -> Vec<(i32, f32)> {
    if pushed == values {
        return Vec::new();
    }
    values
        .iter()
        .filter(|&&(index, value)| {
            index < param_count
                && match pushed.binary_search_by(|(i, _)| i.cmp(&index)) {
                    Ok(at) => pushed[at].1 != value,
                    Err(_) => true,
                }
        })
        .copied()
        .collect()
}

/// `endHosted`'s gate: any hosted reference (played by someone, or carrying values).
pub fn any_hosted(song: &Song) -> bool {
    let mut any = false;
    remote_plugins::for_each_ref(song, |r, _| any = any || r.played_by != 0 || !r.values.is_empty());
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{ChannelDef, EffectKind, EffectSlot, InstrumentKind, MixerTrack};

    // tests/Remote190aiTests.inc: remote190aiSynth()
    fn synth() -> Shared {
        Shared {
            id: "VST3-HostSynth-1a2b3c-4d5e6f".into(),
            name: "HostSynth".into(),
            vendor: "Somebody".into(),
            format: "VST3".into(),
            instrument: true,
            params: vec![
                Param { index: 0, name: "Cutoff".into(), unit: "Hz".into(), low: "20 Hz".into(), high: "20 kHz".into(), def: 0.5, steps: 0, step_names: vec![] },
                Param {
                    index: 1,
                    name: "Wave".into(),
                    unit: String::new(),
                    low: "Sine".into(),
                    high: "Square".into(),
                    def: 0.0,
                    steps: 3,
                    step_names: vec!["Sine".into(), "Saw".into(), "Square".into()],
                },
            ],
        }
    }

    fn no_timeline(_: &Song, _: usize) -> bool {
        false
    }
    fn hash(_: &Song, _: usize, _: usize) -> String {
        "h".into()
    }

    fn song_with_refs() -> (Song, Place, Place) {
        let uid = (2u64 << 40) | 3;
        let mut song = Song::default();
        let mut channel = ChannelDef::default();
        channel.instrument = InstrumentKind::Plugin;
        channel.uid = uid;
        channel.plugin.id = "synth".into();
        channel.plugin.played_by = 2;
        song.channels.push(channel);
        song.mixer.resize(2, MixerTrack::default());
        let mut effect = EffectSlot::default();
        effect.kind = EffectKind::Plugin;
        effect.plugin.id = "synth".into();
        effect.plugin.played_by = 2;
        song.mixer[1].effects.push(effect);
        (
            song,
            Place { part: Key::new(Kind::Channel, uid, 0), slot: -1 },
            Place { part: Key::new(Kind::Insert, 1, 0), slot: 0 },
        )
    }

    fn shared() -> Vec<Shared> {
        let mut s = synth();
        s.id = "synth".into();
        vec![s]
    }

    // tests/Remote190aiTests.inc's synth, over the wire and back (sharedToVar/sharedFromVar)
    #[test]
    fn shared_wire_round_trip_and_bounds() {
        let wire = shared_to_value(&shared());
        let back = shared_from_value(&wire);
        assert_eq!(back, shared());
        let obj = wire.as_array().unwrap()[0].as_object().unwrap();
        assert_eq!(
            obj.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["id", "name", "vendor", "format", "instrument", "params"]
        );
        let row = obj.iter().find(|(k, _)| k == "params").unwrap().1.as_array().unwrap()[1].as_array().unwrap();
        assert_eq!(row.len(), 8);
        assert_eq!(row[7], Json::Array(vec!["Sine".into(), "Saw".into(), "Square".into()].into_iter().map(Json::String).collect()));

        // what arrives is bounded before it is cleaned: long texts, a short row, extra step names
        let mut big = synth();
        big.name = "n".repeat(200);
        big.params[0].name = "p".repeat(200);
        big.params.push(Param { index: 9, ..Param::default() });
        let mut wire = shared_to_value(&[big]);
        let Json::Array(plugins) = &mut wire else { panic!("array") };
        let Json::Array(params) = plugins[0].get_mut("params").unwrap() else { panic!("array") };
        params.push(Json::Array(vec![Json::Number(5.0)])); // a row too short to read
        let Json::Array(sp) = &mut params[1] else { panic!("array") };
        sp[7] = Json::Array((0..40).map(|i| Json::String(format!("s{i}"))).collect());
        let back = shared_from_value(&wire);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name.len(), remote_plugins::MAX_TEXT);
        assert_eq!(back[0].params[0].name.len(), remote_plugins::MAX_TEXT);
        assert_eq!(back[0].params.len(), 3, "the short row is skipped, the indexed ones kept");
        assert!(back[0].params[1].step_names.len() <= remote_plugins::MAX_STEPS as usize);

        assert!(shared_from_value(&Json::Null).is_empty());
        assert!(shared_from_value(&Json::String("x".into())).is_empty());
    }

    #[test]
    fn busy_keys_round_trip_and_are_bounded() {
        let channel = Key::new(Kind::Channel, (2u64 << 40) | 3, 0);
        let insert = Key::new(Kind::Insert, 1, 0);
        let keys: BTreeSet<Key> = [channel, insert, Key::new(Kind::Pattern, 9, 0)].into_iter().collect();
        let wire = keys_to_value(&keys);
        assert_eq!(wire.as_array().unwrap().len(), 3);
        // only channels and inserts survive, duplicates collapse
        let back = keys_from_value(&Json::Array(vec![
            Json::String(channel.to_wire()),
            Json::String(channel.to_wire()),
            Json::String("p:0000000000000009".into()),
            Json::String("m:1".into()),
            Json::String("nonsense".into()),
            Json::Number(3.0),
        ]));
        assert_eq!(back, [channel, insert].into_iter().collect::<BTreeSet<_>>());
        // the cap: 4096 distinct parts
        let many: Vec<Json> = (1..6000).map(|a| Json::String(Key::new(Kind::Channel, a, 0).to_wire())).collect();
        assert_eq!(keys_from_value(&Json::Array(many)).len(), MAX_BUSY_KEYS);
        assert!(keys_from_value(&Json::Null).is_empty());
    }

    #[test]
    fn sharing_and_what_guests_are_told() {
        let mut list = Vec::new();
        let describe = |id: &str| Ok::<Shared, String>(Shared { id: id.into(), ..shared()[0].clone() });
        assert_eq!(share_plugin(&mut list, "synth", true, true, &describe).unwrap(), ShareOutcome::Added);
        assert_eq!(share_plugin(&mut list, "synth", true, true, &describe).unwrap(), ShareOutcome::Unchanged);
        assert_eq!(share_plugin(&mut list, "nope", false, true, &describe).unwrap(), ShareOutcome::Unchanged);
        // not the host of an active session: even switching off is refused
        assert_eq!(
            share_plugin(&mut list, "synth", false, false, &describe).unwrap_err(),
            "Only the host of a live session can share plugins."
        );
        // a plugin that cannot be loaded here: its why-text is the error
        let fail = |_: &str| Err("it crashed".to_string());
        assert_eq!(share_plugin(&mut list, "bad", true, true, &fail).unwrap_err(), "it crashed");
        for i in 0..remote_plugins::MAX_SHARED - 1 {
            list.push(Shared { id: format!("p{i}"), ..Shared::default() });
        }
        assert_eq!(list.len(), remote_plugins::MAX_SHARED);
        assert_eq!(
            share_plugin(&mut list, "new", true, true, &describe).unwrap_err(),
            format!("You can share up to {} plugins at once.", remote_plugins::MAX_SHARED)
        );
        assert_eq!(share_plugin(&mut list, "synth", false, true, &describe).unwrap(), ShareOutcome::Removed);
        assert!(remote_plugins::find(&list, "synth").is_none());

        // sendShared: accepted guests only, a listener gets the empty list, rbusy follows for one guest
        let busy: BTreeSet<Key> = [Key::new(Kind::Channel, 9, 0)].into_iter().collect();
        let peers = [(1, true, false), (2, true, true), (3, false, false)];
        let all = shared_messages(&peers, 0, &shared(), &busy);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].1.get("plugins").unwrap(), &shared_to_value(&shared()));
        assert_eq!(all[1].0, 2);
        assert_eq!(all[1].1.get("plugins").unwrap(), &Json::Array(vec![]));
        let one = shared_messages(&peers, 2, &shared(), &busy);
        assert_eq!(one.len(), 2, "the shared list, then the busy update");
        assert_eq!(one[1].1.get("t").unwrap(), &Json::String("rbusy".into()));
        assert_eq!(one[1].1.get("keys").unwrap(), &keys_to_value(&busy));
        assert_eq!(shared_messages(&peers, 2, &shared(), &BTreeSet::new()).len(), 1);

        assert!(may_use_shared_plugins(false, true, false, false));
        assert!(!may_use_shared_plugins(true, true, false, false));
        assert!(!may_use_shared_plugins(false, true, true, false));
        assert!(!may_use_shared_plugins(false, false, false, false));
        assert!(!may_use_shared_plugins(false, true, false, true));
        assert_eq!(played_by_name(true, 2, 1, &|t| format!("guest{t}")), "guest2");
        assert_eq!(played_by_name(true, 1, 1, &|t| format!("guest{t}")), "");
        assert_eq!(played_by_name(false, 2, 1, &|t| format!("guest{t}")), "");
    }

    #[test]
    fn guest_busy_and_admission() {
        let (mut song, channel_place, _) = song_with_refs();
        // setHostedBusy: my own parts are not news to me
        let mine = Key::new(Kind::Channel, (2u64 << 40) | 3, 0);
        let other = Key::new(Kind::Insert, 1, 0);
        let filtered = filtered_hosted_busy([mine, other].into_iter().collect(), &song, 2);
        assert_eq!(filtered, [other].into_iter().collect::<BTreeSet<_>>());
        assert_eq!(filtered_hosted_busy([mine].into_iter().collect(), &song, 2), BTreeSet::new());

        // handleRemotePlugins on a guest
        let mut list = Vec::new();
        let mut busy = BTreeSet::new();
        let mut msg = Json::Object(Vec::new());
        msg.set("plugins", shared_to_value(&shared()));
        assert_eq!(handle_remote_plugins(false, "shared", &msg, &mut list, &mut busy), Some(true));
        assert_eq!(list, shared());
        assert_eq!(handle_remote_plugins(false, "shared", &msg, &mut list, &mut busy), Some(false), "no change, no notice");
        msg.set("keys", keys_to_value(&filtered));
        assert_eq!(handle_remote_plugins(false, "rbusy", &msg, &mut list, &mut busy), Some(true));
        assert_eq!(busy, filtered);
        assert_eq!(handle_remote_plugins(false, "transport", &msg, &mut list, &mut busy), None);
        assert_eq!(handle_remote_plugins(true, "shared", &msg, &mut list, &mut busy), None, "the host ignores them");

        // admitHosted: a guest's proposal is sanitized, then rate-limited (remote190ai_parameter_edits_are_rate_limited)
        remote_plugins::ref_at_mut(&mut song, channel_place).unwrap().values = vec![(0, 0.8)];
        let confirmed = song.clone();
        let mut carrier = song.clone();
        let r = remote_plugins::ref_at_mut(&mut carrier, channel_place).unwrap();
        r.played_by = 2;
        r.state = "secret".into();
        r.values = vec![(0, 0.81), (1, 0.2)];
        let mut patch = Patch { changed: vec![channel_place.part], removed: vec![], carrier };
        let mut limiter = Limiter::new(10.0, 2.0);
        assert!(admit_hosted(2, &mut patch, &confirmed, &mut limiter, 1000.0));
        let r = remote_plugins::ref_at(&patch.carrier, channel_place).unwrap();
        assert_eq!(r.played_by, lynx_core::song::project::session::HOST_TAG);
        assert!(r.state.str().is_empty());
        assert!(!admit_hosted(2, &mut patch, &confirmed, &mut limiter, 1000.0), "the burst is spent");

        // addHostedRenders: the host renders a guest's shared part, once
        // (on the host the reference is played by the host tag, after sanitize)
        remote_plugins::ref_at_mut(&mut song, channel_place).unwrap().played_by =
            lynx_core::song::project::session::HOST_TAG;
        let needed: BTreeSet<Key> = [channel_place.part].into_iter().collect();
        let mut keys = vec![channel_place.part];
        add_hosted_renders(&mut keys, &song, &needed, 1, &shared(), &|_| false);
        assert_eq!(keys.len(), 1, "already there");
        let mut keys = Vec::new();
        add_hosted_renders(&mut keys, &song, &needed, 1, &shared(), &|_| false);
        assert_eq!(keys, vec![channel_place.part]);
        let mut keys = Vec::new();
        add_hosted_renders(&mut keys, &song, &needed, 1, &[], &|_| false);
        assert!(keys.is_empty(), "nothing shared, nothing rendered");
    }

    fn with_notes(song: &mut Song) {
        let mut pattern = Pattern::default();
        pattern.uid = 77;
        let mut note = Note::default();
        note.channel = 0;
        pattern.notes.push(note);
        song.patterns.push(pattern);
    }

    #[test]
    fn hosted_state_branches() {
        let (mut song, channel_place, insert_place) = song_with_refs();
        let busy = BTreeSet::new();
        let state = |song: &Song, place: Place, shared: &[Shared], busy: &BTreeSet<Key>, active: bool, live: bool| {
            hosted_state(song, place, shared, &busy.clone(), active, live, &no_timeline, &hash)
        };
        // not hosted / inactive / host away / not shared / busy
        assert_eq!(state(&song, Place { part: channel_place.part, slot: 9 }, &shared(), &busy, true, true), HostedState::None);
        assert_eq!(state(&song, channel_place, &shared(), &busy, false, true), HostedState::None);
        assert_eq!(state(&song, channel_place, &shared(), &busy, true, false), HostedState::HostAway);
        assert_eq!(state(&song, channel_place, &[], &busy, true, true), HostedState::NotShared);
        let busy_channel: BTreeSet<Key> = [channel_place.part].into_iter().collect();
        assert_eq!(state(&song, channel_place, &shared(), &busy_channel, true, true), HostedState::Updating);
        // a channel with no notes on it has nothing to render
        assert_eq!(state(&song, channel_place, &shared(), &busy, true, true), HostedState::NoNotes);
        // an insert plays its timeline stem when there is one
        assert_eq!(state(&song, insert_place, &shared(), &busy, true, true), HostedState::Updating);
        song.mixer[1].stand_ins.push(StandIn { pattern: 0, r#loop: false, source_hash: "h".into(), ..StandIn::default() });
        assert_eq!(state(&song, insert_place, &shared(), &busy, true, true), HostedState::UpToDate);
        song.mixer[1].stand_ins.clear();
        song.mixer[1].stand_ins.push(StandIn { pattern: 0, r#loop: true, ..StandIn::default() });
        assert_eq!(state(&song, insert_place, &shared(), &busy, true, true), HostedState::Updating, "the loop stem is not the timeline stem");

        // pattern stems: the source hash decides
        with_notes(&mut song);
        assert_eq!(state(&song, channel_place, &shared(), &busy, true, true), HostedState::Updating, "no stem yet");
        song.channels[0].stand_ins.push(StandIn { pattern: 77, r#loop: false, source_hash: "old".into(), ..StandIn::default() });
        assert_eq!(state(&song, channel_place, &shared(), &busy, true, true), HostedState::Updating, "stale render");
        song.channels[0].stand_ins[0].source_hash = "h".into();
        assert_eq!(state(&song, channel_place, &shared(), &busy, true, true), HostedState::UpToDate);
        // a timeline channel needs the timeline stem instead
        let timeline = hosted_state(&song, channel_place, &shared(), &busy, true, true, &|_, _| true, &hash);
        assert_eq!(timeline, HostedState::Updating);
        song.channels[0].stand_ins.push(StandIn { pattern: 0, r#loop: false, source_hash: "h".into(), ..StandIn::default() });
        assert_eq!(
            hosted_state(&song, channel_place, &shared(), &busy, true, true, &|_, _| true, &hash),
            HostedState::UpToDate
        );

        // the stamp cache: a hit at the same stamp, a miss at the next
        let mut cache = HostedStateCache::default();
        let first = hosted_state_cached(&mut cache, 5, &song, channel_place, &shared(), &busy, true, true, &no_timeline, &hash);
        assert_eq!(first, HostedState::UpToDate);
        song.channels[0].stand_ins.clear();
        assert_eq!(
            hosted_state_cached(&mut cache, 5, &song, channel_place, &shared(), &busy, true, true, &no_timeline, &hash),
            HostedState::UpToDate,
            "the stamp still matches"
        );
        assert_eq!(
            hosted_state_cached(&mut cache, 6, &song, channel_place, &shared(), &busy, true, true, &no_timeline, &hash),
            HostedState::Updating
        );
        cache.clear();
        assert_eq!(cache.get(channel_place, 6), None);
        assert_eq!(channel_of(&song, song.channels[0].uid), Some(0));
        assert_eq!(channel_of(&song, 0), None);
    }

    #[test]
    fn captured_and_pushed_values() {
        let mut reference = PluginRef::default();
        reference.values = vec![(0, 0.5), (1, 0.25)];
        // within sameValue the song's value wins; outside it the plugin's stands
        let read = vec![(0, 0.501), (1, 0.9), (2, 0.3)];
        assert_eq!(captured_values(&read, &reference), vec![(0, 0.5), (1, 0.9), (2, 0.3)]);
        assert_eq!(captured_values(&read, &PluginRef::default()), read, "no song value to snap to");

        let pushed = vec![(0, 0.5), (2, 0.3)];
        assert!(values_to_push(&pushed, &pushed, 10).is_empty(), "the instance has them already");
        // changed, new and out-of-range values
        let values = vec![(0, 0.5), (1, 0.25), (2, 0.31), (99, 1.0)];
        assert_eq!(values_to_push(&pushed, &values, 200), vec![(1, 0.25), (2, 0.31), (99, 1.0)]);
        assert_eq!(values_to_push(&pushed, &values, 3), vec![(1, 0.25), (2, 0.31)]);

        let (mut song, channel_place, insert_place) = song_with_refs();
        assert!(any_hosted(&song));
        remote_plugins::ref_at_mut(&mut song, channel_place).unwrap().played_by = 0;
        remote_plugins::ref_at_mut(&mut song, insert_place).unwrap().played_by = 0;
        assert!(!any_hosted(&song));
        remote_plugins::ref_at_mut(&mut song, channel_place).unwrap().values = vec![(0, 0.5)];
        assert!(any_hosted(&song), "values alone count");
    }
}

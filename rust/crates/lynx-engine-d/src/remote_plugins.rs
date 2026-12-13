//! Remote plugins' pure model. Port of `src/core/RemotePlugins.{h,cpp}`: what the host tells
//! guests about a shared plugin, the parameter values on a `PluginRef`, the rate limit, the
//! editor's outbox, the song-wide visitors (`for_each_ref`, `ref_at`, `uses`, `sanitize`,
//! `value_edits`, `to_render`, `end_session`).
//!
//! Boundary: the running plugin instances and the wire messages (`shared` / `rbusy`) are the
//! engine's `LiveRemotePlugins` (host/guest wiring in `live_sessions`); the pure rules are here.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::{EffectKind, InstrumentKind, PluginRef, Song};

use crate::live_session::{owner_of, plugins_of_channel, plugins_of_mixer, unplayable, Key, Kind, Patch};

/// Plugins a host shares at once.
pub const MAX_SHARED: usize = 32;
/// Parameters listed per plugin (and values kept on a `PluginRef`).
pub const MAX_PARAMS: usize = 1024;
/// A stepped parameter with up to this many steps lists their names.
pub const MAX_STEPS: i32 = 32;
/// Bytes of a name / unit / value text.
pub const MAX_TEXT: usize = 64;

/// One parameter of a shared plugin as the guest's editor shows it. The value is always 0..1
/// (the plugin's normalized range); `low` / `high` are the plugin's texts for 0 and 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Param {
    pub index: i32,
    pub name: String,
    pub unit: String,
    pub low: String,
    pub high: String,
    pub def: f32,
    pub steps: i32,
    pub step_names: Vec<String>,
}

/// A plugin the host shares: its id on the host's computer (what a guest's `PluginRef` carries),
/// how to show it, and its parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub instrument: bool,
    pub params: Vec<Param>,
}

fn cut_text(s: &mut String, max: usize) {
    s.retain(|c| (c as u32) >= 0x20 && c != '\u{7f}');
    if s.len() <= max {
        return;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
}

fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

/// Cuts a shared plugin to the limits: text sizes, counts, unique indices, 0..1 values.
pub fn clean_shared(shared: &mut Shared) {
    cut_text(&mut shared.id, 512);
    cut_text(&mut shared.name, MAX_TEXT);
    cut_text(&mut shared.vendor, MAX_TEXT);
    cut_text(&mut shared.format, 16);
    shared.params.truncate(MAX_PARAMS);
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(shared.params.len());
    for mut p in std::mem::take(&mut shared.params) {
        if p.index < 0 || p.index >= 1 << 20 || !seen.insert(p.index) {
            continue;
        }
        cut_text(&mut p.name, MAX_TEXT);
        cut_text(&mut p.unit, 16);
        cut_text(&mut p.low, 32);
        cut_text(&mut p.high, 32);
        p.def = unit(p.def);
        p.steps = if p.steps < 2 { 0 } else { p.steps.min(1 << 16) };
        if p.steps == 0 || p.steps > MAX_STEPS || p.step_names.len() as i32 != p.steps {
            p.step_names.clear();
        }
        for n in &mut p.step_names {
            cut_text(n, 32);
        }
        kept.push(p);
    }
    shared.params = kept;
}

/// Cuts a shared list to `MAX_SHARED`, cleans each, and drops empty or repeated ids.
pub fn clean(list: &mut Vec<Shared>) {
    list.truncate(MAX_SHARED);
    let mut seen = BTreeSet::new();
    let mut kept = Vec::new();
    for mut s in std::mem::take(list) {
        clean_shared(&mut s);
        if !s.id.is_empty() && seen.insert(s.id.clone()) {
            kept.push(s);
        }
    }
    *list = kept;
}

pub fn find<'a>(list: &'a [Shared], id: &str) -> Option<&'a Shared> {
    list.iter().find(|s| s.id == id)
}

/// The value of `index` on the reference, or `fallback`.
pub fn value_of(reference: &PluginRef, index: i32, fallback: f32) -> f32 {
    reference.values.iter().find(|(i, _)| *i == index).map(|(_, v)| *v).unwrap_or(fallback)
}

/// Sets one value (kept sorted by index); false when nothing changed or the index is out of range.
pub fn set_value(reference: &mut PluginRef, index: i32, value: f32) -> bool {
    if index < 0 || index >= 1 << 20 {
        return false;
    }
    let value = unit(value);
    let at = reference.values.binary_search_by(|(i, _)| i.cmp(&index));
    match at {
        Ok(at) => {
            if reference.values[at].1 == value {
                return false;
            }
            reference.values[at].1 = value;
            true
        }
        Err(at) => {
            if reference.values.len() >= MAX_PARAMS {
                return false;
            }
            reference.values.insert(at, (index, value));
            true
        }
    }
}

/// Sorted, one per index, 0..1, at most `MAX_PARAMS`, no NaN.
pub fn clean_values(reference: &mut PluginRef) {
    let mut by_index = BTreeMap::new();
    for (i, v) in &reference.values {
        if *i >= 0 && *i < 1 << 20 && by_index.len() < MAX_PARAMS {
            by_index.insert(*i, unit(*v)); // the last one of an index wins
        }
    }
    reference.values = by_index.into_iter().collect();
}

/// The reference a guest puts on a channel / slot for a shared plugin.
pub fn make_ref(shared: &Shared, played_by: u32) -> PluginRef {
    let mut reference = PluginRef::default();
    reference.id = shared.id.clone();
    reference.name = shared.name.clone();
    reference.played_by = played_by;
    reference
}

/// Where a plugin reference lives: a channel (part = its key) or an effect slot of an insert
/// (part = the insert, slot = the effect; slot -1 = the channel's instrument).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub part: Key,
    pub slot: i32,
}

impl Default for Place {
    fn default() -> Self {
        Self { part: Key::default(), slot: -1 }
    }
}

/// Who uses a plugin played by someone: the part, its owner and the plugin id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub place: Place,
    pub owner: u32,
    pub id: String,
}

/// Every third-party plugin reference of the song's channels and insert slots (not the ones
/// inside a Patcher).
pub fn for_each_ref(song: &Song, mut f: impl FnMut(&PluginRef, Place)) {
    for c in song.channels.iter() {
        if c.instrument == InstrumentKind::Plugin {
            f(&c.plugin, Place { part: Key::new(Kind::Channel, c.uid, 0), slot: -1 });
        }
    }
    for t in 0..song.mixer.size() {
        for (s, e) in song.mixer[t].effects.iter().enumerate() {
            if e.kind == EffectKind::Plugin {
                f(&e.plugin, Place { part: Key::new(Kind::Insert, t as u64, 0), slot: s as i32 });
            }
        }
    }
}

pub fn for_each_ref_mut(song: &mut Song, mut f: impl FnMut(&mut PluginRef, Place)) {
    for i in 0..song.channels.size() {
        let c = &mut song.channels[i];
        if c.instrument == InstrumentKind::Plugin {
            f(&mut c.plugin, Place { part: Key::new(Kind::Channel, c.uid, 0), slot: -1 });
        }
    }
    for t in 0..song.mixer.size() {
        let track = &mut song.mixer[t];
        for (s, e) in track.effects.edit().iter_mut().enumerate() {
            if e.kind == EffectKind::Plugin {
                f(&mut e.plugin, Place { part: Key::new(Kind::Insert, t as u64, 0), slot: s as i32 });
            }
        }
    }
}

pub fn ref_at(song: &Song, place: Place) -> Option<&PluginRef> {
    if place.part.kind == Kind::Channel && place.slot < 0 {
        let mut found = None;
        for c in song.channels.iter() {
            if c.uid == place.part.a && c.uid != 0 && c.instrument == InstrumentKind::Plugin {
                found = Some(&c.plugin);
            }
        }
        found
    } else if place.part.kind == Kind::Insert && (place.part.a as usize) < song.mixer.size() && place.slot >= 0 {
        song.mixer[place.part.a as usize]
            .effects
            .get(place.slot as usize)
            .filter(|e| e.kind == EffectKind::Plugin)
            .map(|e| &e.plugin)
    } else {
        None
    }
}

pub fn ref_at_mut(song: &mut Song, place: Place) -> Option<&mut PluginRef> {
    if place.part.kind == Kind::Channel && place.slot < 0 {
        let mut found = None;
        for i in 0..song.channels.size() {
            let c = &song.channels[i];
            if c.uid == place.part.a && c.uid != 0 && c.instrument == InstrumentKind::Plugin {
                found = Some(i);
            }
        }
        found.map(|i| &mut song.channels[i].plugin)
    } else if place.part.kind == Kind::Insert && (place.part.a as usize) < song.mixer.size() && place.slot >= 0 {
        song.mixer[place.part.a as usize]
            .effects
            .edit()
            .get_mut(place.slot as usize)
            .filter(|e| e.kind == EffectKind::Plugin)
            .map(|e| &mut e.plugin)
    } else {
        None
    }
}

/// Who uses a plugin played by `by`: the part and its owner (the host's "used by" list).
pub fn uses(song: &Song, by: u32) -> Vec<Use> {
    let mut out = Vec::new();
    for_each_ref(song, |r, place| {
        if by != 0 && r.played_by == by {
            out.push(Use { place, owner: owner_of(place.part, song), id: r.id.clone() });
        }
    });
    out
}

/// What a guest's proposal may say about hosted plugins, applied before the authority judges it:
/// a reference played by someone can only be played by the host; it carries no state (a shared
/// plugin's state never crosses the network) and clean values.
pub fn sanitize(song: &mut Song, host_tag: u32) {
    for_each_ref_mut(song, |r, _| {
        if r.played_by == 0 {
            r.values.clear(); // values only mean something on a hosted plugin
            return;
        }
        r.played_by = host_tag;
        r.state.clear();
        r.foreign = Default::default();
        clean_values(r);
    });
}

/// How many hosted parameter values the patch changes against `confirmed` (what the limiter
/// counts).
pub fn value_edits(confirmed: &Song, patch: &Patch) -> i32 {
    let changed: BTreeSet<Key> = patch.changed.iter().copied().collect();
    let mut edits = 0;
    for_each_ref(&patch.carrier, |r, place| {
        if r.played_by == 0 || !changed.contains(&place.part) {
            return;
        }
        match ref_at(confirmed, place) {
            None => edits += r.values.len() as i32, // a new hosted plugin: what it starts with
            Some(old) if old.id != r.id => edits += r.values.len() as i32,
            Some(old) => {
                for (i, v) in &r.values {
                    if value_of(old, *i, -1.0) != *v {
                        edits += 1;
                    }
                }
            }
        }
    });
    edits
}

/// Of the parts someone needs (`needed`), the ones participant `me` renders FOR THEIR OWNERS:
/// parts of other people in which every plugin played by `me` is shared right now (`shared`
/// by plugin id) and installed here (`missing` says a plugin is not installed here).
/// `live_session::to_render` covers a participant's own parts.
pub fn to_render(
    song: &Song,
    needed: &BTreeSet<Key>,
    me: u32,
    missing: &dyn Fn(&PluginRef) -> bool,
    shared: &dyn Fn(&str) -> bool,
) -> Vec<Key> {
    let mut out = Vec::new();
    if me == 0 {
        return out;
    }
    let here = unplayable(song, missing);
    for k in needed {
        if here.contains(k) || owner_of(*k, song) == me {
            continue; // (a plugin of it is not here, or it is this participant's own: live_session::to_render)
        }
        let mut refs: Vec<&PluginRef> = Vec::new();
        match k.kind {
            Kind::Channel => {
                for c in song.channels.iter() {
                    if c.uid == k.a && c.uid != 0 {
                        plugins_of_channel(c, &mut refs);
                    }
                }
            }
            Kind::Insert => {
                if k.a > 0 && (k.a as usize) < song.mixer.size() {
                    plugins_of_mixer(&song.mixer[k.a as usize], &mut refs);
                }
            }
            _ => {}
        }
        let mut mine = false;
        let mut all_shared = true;
        for r in &refs {
            if r.played_by == me {
                mine = true;
                all_shared = all_shared && shared(&r.id);
            }
        }
        if mine && all_shared {
            out.push(*k);
        }
    }
    out
}

/// The session is over: nobody plays anything for anyone any more. Clears `playedBy` (and, with
/// `values`, the values: the host captures the plugin's real state first; a guest keeps the audio
/// stand-ins only).
pub fn end_session(song: &mut Song, values: bool) {
    for_each_ref_mut(song, |r, _| {
        r.played_by = 0;
        if values {
            r.values.clear();
        }
    });
}

/// Parameter edits are rate-limited per guest: a bucket of `burst` value changes refilled at
/// `per_second`.
pub struct Limiter {
    rate: f64,
    capacity: f64,
    buckets: BTreeMap<u32, Bucket>,
}

struct Bucket {
    tokens: f64,
    at_ms: f64,
    used: bool,
}

impl Limiter {
    pub fn new(per_second: f64, burst: f64) -> Self {
        Self { rate: per_second, capacity: burst, buckets: BTreeMap::new() }
    }

    /// Whether `edits` value changes by `tag` at `now_ms` are within the limit (counted when they are).
    pub fn allow(&mut self, tag: u32, now_ms: f64, edits: i32) -> bool {
        if edits <= 0 {
            return true;
        }
        let b = self.buckets.entry(tag).or_insert(Bucket { tokens: 0.0, at_ms: 0.0, used: false });
        if !b.used {
            b.tokens = self.capacity;
            b.at_ms = now_ms;
            b.used = true;
        }
        b.tokens = self.capacity.min(b.tokens + (now_ms - b.at_ms).max(0.0) / 1000.0 * self.rate);
        b.at_ms = now_ms;
        if edits as f64 > b.tokens {
            return false;
        }
        b.tokens -= edits as f64;
        true
    }
}

/// The guest's parameter editor writes through this: slider moves are collected and written to
/// the song a few times a second, and a value the session then undid is written again while it is
/// fresh.
pub struct Outbox {
    interval: f64,
    retry: f64,
    max_tries: i32,
    last_write_ms: f64,
    wanted: BTreeMap<i32, Entry>,
}

struct Entry {
    value: f32,
    written_ms: f64,
    tries: i32,
}

impl Outbox {
    pub fn new(every_ms: f64, retry_ms: f64, tries: i32) -> Self {
        Self { interval: every_ms, retry: retry_ms, max_tries: tries, last_write_ms: -1.0e12, wanted: BTreeMap::new() }
    }

    pub fn set(&mut self, index: i32, value: f32, _now_ms: f64) {
        self.wanted.insert(index, Entry { value: unit(value), written_ms: -1.0, tries: 0 });
    }

    /// What the editor shows for a parameter while its value is on the way (`None`: what the song has).
    pub fn showing(&self, index: i32) -> Option<f32> {
        self.wanted.get(&index).map(|e| e.value)
    }

    /// The values to write now, given what the song has (empty: nothing, or too soon after the
    /// last write). Values that arrived, and values tried `tries` times, are forgotten.
    pub fn due(&mut self, reference: &PluginRef, now_ms: f64) -> Vec<(i32, f32)> {
        self.wanted.retain(|index, e| {
            let arrived = e.written_ms >= 0.0 && value_of(reference, *index, -1.0) == e.value;
            let done = (arrived && now_ms - e.written_ms >= self.retry * 2.0)
                || (!arrived && e.tries >= self.max_tries && now_ms - e.written_ms >= self.retry);
            !done
        });
        let mut out = Vec::new();
        if now_ms - self.last_write_ms < self.interval {
            return out;
        }
        for (index, e) in self.wanted.iter_mut() {
            if value_of(reference, *index, -1.0) == e.value {
                continue;
            }
            if e.written_ms >= 0.0 && now_ms - e.written_ms < self.retry {
                continue; // written a moment ago: the host's answer may still be on its way
            }
            out.push((*index, e.value));
            e.written_ms = now_ms;
            e.tries += 1;
        }
        if !out.is_empty() {
            self.last_write_ms = now_ms;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    // tests/Remote190aiTests.inc: remote190ai_values_and_what_arrives_are_bounded
    #[test]
    fn values_and_what_arrives_are_bounded() {
        let mut reference = PluginRef::default();
        assert!(set_value(&mut reference, 7, 0.25));
        assert!(set_value(&mut reference, 2, 2.0));
        assert!(set_value(&mut reference, 5, -1.0));
        assert!(!set_value(&mut reference, 7, 0.25), "nothing changed");
        assert!(!set_value(&mut reference, -1, 0.5) && !set_value(&mut reference, 1 << 20, 0.5));
        assert_eq!(reference.values, vec![(2, 1.0), (5, 0.0), (7, 0.25)], "sorted, 0..1");
        assert_eq!(value_of(&reference, 7, 0.9), 0.25);
        assert_eq!(value_of(&reference, 3, 0.9), 0.9);
        assert!(set_value(&mut reference, 7, f32::NAN));
        assert_eq!(value_of(&reference, 7, 0.9), 0.0, "never a NaN");

        reference.values = vec![(9, 0.5), (3, 7.0), (9, 0.75), (-4, 0.1), (1 << 21, 0.1), (1, f32::NAN)];
        clean_values(&mut reference);
        assert_eq!(reference.values, vec![(1, 0.0), (3, 1.0), (9, 0.75)]);
        for i in 0..5000 {
            reference.values.push((i + 10, 0.5));
        }
        clean_values(&mut reference);
        assert_eq!(reference.values.len(), MAX_PARAMS);

        // a shared plugin's description as it arrives: sizes, counts, duplicate indices, control characters
        let mut s = synth();
        s.name = format!("{}\n\t", "n".repeat(300));
        s.params[0].name = "Cut\u{1}off".into();
        s.params[0].def = 9.0;
        let duplicate = s.params[0].clone();
        s.params.push(duplicate);
        s.params.push(Param { index: -3, name: "bad".into(), ..Param::default() });
        s.params.push(Param { index: 40, name: "Steps without names".into(), steps: 4, step_names: vec!["a".into(), "b".into()], ..Param::default() });
        clean_shared(&mut s);
        assert_eq!(s.name.len(), MAX_TEXT);
        assert_eq!(s.params.len(), 3);
        assert_eq!(s.params[0].name, "Cutoff");
        assert_eq!(s.params[0].def, 1.0);
        assert_eq!(s.params[2].steps, 4);
        assert!(s.params[2].step_names.is_empty());

        let mut list = vec![synth(); 40];
        clean(&mut list);
        assert_eq!(list.len(), 1, "one per plugin id");
        for i in 0..40 {
            let mut s = synth();
            s.id += &i.to_string();
            list.push(s);
        }
        clean(&mut list);
        assert_eq!(list.len(), MAX_SHARED);
        assert!(find(&list, &synth().id).is_some());
        assert!(find(&list, "nope").is_none());

        let made = make_ref(&synth(), 7);
        assert_eq!(made.id, synth().id);
        assert_eq!(made.name, "HostSynth");
        assert_eq!(made.played_by, 7);
        assert!(made.state.str().is_empty());
        assert!(made.values.is_empty());
    }

    #[test]
    fn limiter_refills() {
        let mut limiter = Limiter::new(10.0, 20.0);
        assert!(limiter.allow(1, 0.0, 20));
        assert!(!limiter.allow(1, 0.0, 1));
        assert!(limiter.allow(1, 1000.0, 10)); // one second refills ten
        assert!(limiter.allow(2, 1000.0, 20)); // another guest has its own bucket
        assert!(limiter.allow(1, 1000.0, 0)); // no edits always pass
    }

    #[test]
    fn outbox_writes_at_most_every_interval_and_forgets_arrived_values() {
        let mut reference = PluginRef::default();
        let mut outbox = Outbox::new(200.0, 700.0, 5);
        outbox.set(3, 0.5, 0.0);
        outbox.set(4, 2.0, 0.0);
        assert_eq!(outbox.showing(4), Some(1.0));
        let first = outbox.due(&reference, 1000.0);
        assert_eq!(first, vec![(3, 0.5), (4, 1.0)]);
        assert!(outbox.due(&reference, 1100.0).is_empty(), "too soon after the last write");
        // the song got them: after two retry windows they are forgotten
        set_value(&mut reference, 3, 0.5);
        set_value(&mut reference, 4, 1.0);
        assert!(outbox.due(&reference, 1200.0).is_empty());
        assert!(outbox.due(&reference, 2400.0).is_empty());
        assert_eq!(outbox.showing(3), None);
        assert!(outbox.wanted.is_empty());
    }

    #[test]
    fn outbox_rewrites_an_undone_value_while_fresh() {
        let mut reference = PluginRef::default();
        let mut outbox = Outbox::new(200.0, 700.0, 5);
        outbox.set(1, 0.25, 0.0);
        assert_eq!(outbox.due(&reference, 0.0), vec![(1, 0.25)]);
        // the host's render landed and the edit was refused: the song still has the old value
        assert!(outbox.due(&reference, 300.0).is_empty(), "wait for the retry window");
        assert_eq!(outbox.due(&reference, 800.0), vec![(1, 0.25)]);
    }

    fn song_with_refs() -> (Song, Place, Place) {
        use lynx_core::song::{ChannelDef, EffectSlot, MixerTrack};
        let mut song = Song::default();
        let mut channel = ChannelDef::default();
        channel.instrument = InstrumentKind::Plugin;
        channel.uid = (2u64 << 40) | 3;
        channel.plugin.id = "synth".into();
        song.channels.push(channel);
        song.mixer.resize(2, MixerTrack::default());
        let mut effect = EffectSlot::default();
        effect.kind = EffectKind::Plugin;
        effect.plugin.id = "fx".into();
        song.mixer[1].effects.push(effect);
        let channel_place = Place { part: Key::new(Kind::Channel, (2u64 << 40) | 3, 0), slot: -1 };
        let insert_place = Place { part: Key::new(Kind::Insert, 1, 0), slot: 0 };
        (song, channel_place, insert_place)
    }

    #[test]
    fn finds_refs_and_sanitizes_them() {
        use lynx_core::song::project::session::HOST_TAG;
        let (mut song, channel_place, insert_place) = song_with_refs();
        let mut places = Vec::new();
        for_each_ref(&song, |_, p| places.push(p));
        assert_eq!(places, vec![channel_place, insert_place]);
        assert_eq!(ref_at(&song, channel_place).unwrap().id, "synth");
        assert!(ref_at(&song, Place { part: insert_place.part, slot: 3 }).is_none());

        ref_at_mut(&mut song, channel_place).unwrap().played_by = 2;
        ref_at_mut(&mut song, channel_place).unwrap().state = "secret".into();
        ref_at_mut(&mut song, channel_place).unwrap().values = vec![(1, 2.0), (4, f32::NAN)];
        ref_at_mut(&mut song, insert_place).unwrap().values = vec![(0, 0.5)];
        sanitize(&mut song, HOST_TAG);
        let r = ref_at(&song, channel_place).unwrap();
        assert_eq!(r.played_by, HOST_TAG);
        assert!(r.state.str().is_empty());
        assert_eq!(r.values, vec![(1, 1.0), (4, 0.0)]);
        assert!(ref_at(&song, insert_place).unwrap().values.is_empty(), "values only mean something on a hosted plugin");

        end_session(&mut song, true);
        assert_eq!(ref_at(&song, channel_place).unwrap().played_by, 0);
        assert!(ref_at(&song, channel_place).unwrap().values.is_empty());
    }

    #[test]
    fn lists_uses_and_counts_value_edits() {
        let (mut song, place, _) = song_with_refs();
        ref_at_mut(&mut song, place).unwrap().played_by = 2;
        ref_at_mut(&mut song, place).unwrap().values = vec![(1, 0.5)];
        let list = uses(&song, 2);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].place, place);
        assert_eq!(list[0].id, "synth");
        assert_eq!(list[0].owner, 2); // the uid names who made it
        assert!(uses(&song, 3).is_empty());

        let confirmed = song.clone();
        let mut carrier = song.clone();
        ref_at_mut(&mut carrier, place).unwrap().values = vec![(1, 0.75), (2, 0.25)];
        let patch = Patch { changed: vec![place.part], removed: vec![], carrier };
        assert_eq!(value_edits(&confirmed, &patch), 2); // one changed, one new

        // an unhosted reference or an unchanged key is not counted
        let mut unhosted = song.clone();
        ref_at_mut(&mut unhosted, place).unwrap().played_by = 0;
        ref_at_mut(&mut unhosted, place).unwrap().values = vec![(1, 0.9)];
        assert_eq!(value_edits(&confirmed, &Patch { changed: vec![place.part], removed: vec![], carrier: unhosted }), 0);
        assert_eq!(value_edits(&confirmed, &Patch { changed: vec![], removed: vec![], carrier: patch.carrier.clone() }), 0);
    }
}

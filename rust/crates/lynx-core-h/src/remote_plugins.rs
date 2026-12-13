//! Remote plugins: a guest uses a plugin that only the session's host has. Port of
//! `core/RemotePlugins.{h,cpp}`.
//!
//! The host shares a plugin with the session (opt-in per plugin, only while the session runs).
//! A guest then puts it on a channel / insert slot of their own: a `PluginRef` with the HOST's
//! plugin id, `played_by` = the host and no state. The guest edits notes, automation and
//! parameter values; the host's computer plays the part with its plugin and renders it as
//! stand-ins, which travel to the guest as media. What crosses the network from a guest is music
//! data and values in 0..1 - never a state blob, a preset or a file path.
//!
//! The session itself is the boundary in [`crate::online`]; this module is the pure part.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::channel::{ForeignPlugin, InstrumentKind, PluginRef};
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::Song;

use crate::online::{Key, Kind, LiveSession, Patch, StandIns};

pub const MAX_SHARED: usize = 32; // plugins a host shares at once
pub const MAX_PARAMS: usize = 1024; // parameters listed per plugin (and values kept on a PluginRef)
pub const MAX_STEPS: i32 = 32; // a stepped parameter with up to this many steps lists their names
pub const MAX_TEXT: usize = 64; // bytes of a name / unit / value text

// One parameter of a shared plugin as the guest's editor shows it. The value is always 0..1 (the
// plugin's own normalised range); `low` / `high` are the plugin's texts for 0 and 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Param {
    pub index: i32,
    pub name: String,
    pub unit: String,
    pub low: String,
    pub high: String,
    pub def: f32,  // the plugin's default
    pub steps: i32, // 0 = continuous, else the number of positions
    pub step_names: Vec<String>, // (steps <= MAX_STEPS) the text of each position
}

// A plugin the host shares: its id on the HOST's computer (what a guest's PluginRef carries),
// how to show it, and its parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub instrument: bool,
    pub params: Vec<Param>,
}

// at most `max` bytes, never cutting a UTF-8 sequence, control characters out
fn cut_text(s: &mut String, max: usize) {
    s.retain(|c| !((c as u32) < 0x20 || c == '\u{7f}'));
    if s.len() <= max {
        return;
    }
    let mut end = max;
    while end > 0 && (s.as_bytes()[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    s.truncate(end);
}

fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

// What arrived from the network, cut to the limits above (text sizes, counts, values in 0..1, indices unique).
pub fn clean_shared(shared: &mut Shared) {
    cut_text(&mut shared.id, 512);
    cut_text(&mut shared.name, MAX_TEXT);
    cut_text(&mut shared.vendor, MAX_TEXT);
    cut_text(&mut shared.format, 16);
    if shared.params.len() > MAX_PARAMS {
        shared.params.truncate(MAX_PARAMS);
    }
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(shared.params.len());
    for mut p in shared.params.drain(..) {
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

pub fn clean_shared_list(list: &mut Vec<Shared>) {
    if list.len() > MAX_SHARED {
        list.truncate(MAX_SHARED);
    }
    let mut seen = BTreeSet::new();
    let mut kept = Vec::new();
    for mut s in list.drain(..) {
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

// --- the values on a PluginRef -----------------------------------------------------------------

pub fn value_of(r: &PluginRef, index: i32, fallback: f32) -> f32 {
    for &(i, v) in &r.values {
        if i == index {
            return v;
        }
    }
    fallback
}

// Sets one value (kept sorted by index); false when nothing changed or the index is out of range.
pub fn set_value(r: &mut PluginRef, index: i32, value: f32) -> bool {
    if index < 0 || index >= 1 << 20 {
        return false;
    }
    let value = unit(value);
    let it = r.values.partition_point(|p| p.0 < index);
    if it != r.values.len() && r.values[it].0 == index {
        if r.values[it].1 == value {
            return false;
        }
        r.values[it].1 = value;
        return true;
    }
    if r.values.len() >= MAX_PARAMS {
        return false;
    }
    r.values.insert(it, (index, value));
    true
}

// Sorted, one per index, 0..1, at most MAX_PARAMS, no NaN.
pub fn clean_values(r: &mut PluginRef) {
    let mut by_index: BTreeMap<i32, f32> = BTreeMap::new();
    for &(i, v) in &r.values {
        if i >= 0 && i < 1 << 20 && by_index.len() < MAX_PARAMS {
            by_index.insert(i, unit(v)); // (the last one of an index wins)
        }
    }
    r.values = by_index.into_iter().collect();
}

// The reference a guest puts on a channel / slot for a shared plugin.
pub fn make_ref(shared: &Shared, played_by: u32) -> PluginRef {
    let mut r = PluginRef::default();
    r.id = shared.id.clone();
    r.name = shared.name.clone();
    r.played_by = played_by;
    r
}

// --- the hosted plugins of a song --------------------------------------------------------------

// Where a plugin reference lives: a channel (part = its key) or an effect slot of an insert
// (part = the insert).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Place {
    pub part: Key,
    pub slot: i32, // effect slot; -1 = the channel's instrument
}

// (the mixer index of a track, kept out of the loop above so borrows stay simple)

fn visit_ref(song: &Song, f: &mut dyn FnMut(&PluginRef, Place)) {
    for c in song.channels.as_slice() {
        if c.instrument == InstrumentKind::Plugin {
            f(&c.plugin, Place { part: Key::new(Kind::Channel, c.uid, 0), slot: -1 });
        }
    }
    for (t, track) in song.mixer.as_slice().iter().enumerate() {
        for (s, slot) in track.effects.as_slice().iter().enumerate() {
            if slot.kind == EffectKind::Plugin {
                f(&slot.plugin, Place { part: Key::new(Kind::Insert, t as u64, 0), slot: s as i32 });
            }
        }
    }
}

// Every third-party plugin reference of the song's channels and insert slots (not the ones inside a Patcher).
pub fn for_each_ref(song: &mut Song, mut f: impl FnMut(&mut PluginRef, Place)) {
    // channels
    for c in song.channels.edit() {
        if c.instrument == InstrumentKind::Plugin {
            f(&mut c.plugin, Place { part: Key::new(Kind::Channel, c.uid, 0), slot: -1 });
        }
    }
    // inserts
    let count = song.mixer.size();
    for t in 0..count {
        let effects = song.mixer.as_slice()[t].effects.size();
        for s in 0..effects {
            let slot = &mut song.mixer.edit()[t].effects.edit()[s];
            if slot.kind == EffectKind::Plugin {
                f(&mut slot.plugin, Place { part: Key::new(Kind::Insert, t as u64, 0), slot: s as i32 });
            }
        }
    }
}

pub fn for_each_ref_const(song: &Song, mut f: impl FnMut(&PluginRef, Place)) {
    visit_ref(song, &mut f);
}

pub fn ref_at<'a>(song: &'a mut Song, place: &Place) -> Option<&'a mut PluginRef> {
    if place.part.kind == Kind::Channel && place.slot < 0 {
        for c in song.channels.edit() {
            if c.uid == place.part.a && c.uid != 0 && c.instrument == InstrumentKind::Plugin {
                return Some(&mut c.plugin);
            }
        }
    } else if place.part.kind == Kind::Insert && place.part.a < song.mixer.size() as u64 && place.slot >= 0 {
        let effects = song.mixer.edit()[place.part.a as usize].effects.edit();
        if (place.slot as usize) < effects.len() && effects[place.slot as usize].kind == EffectKind::Plugin {
            return Some(&mut effects[place.slot as usize].plugin);
        }
    }
    None
}

pub fn ref_at_const<'a>(song: &'a Song, place: &Place) -> Option<&'a PluginRef> {
    if place.part.kind == Kind::Channel && place.slot < 0 {
        for c in song.channels.as_slice() {
            if c.uid == place.part.a && c.uid != 0 && c.instrument == InstrumentKind::Plugin {
                return Some(&c.plugin);
            }
        }
    } else if place.part.kind == Kind::Insert && place.part.a < song.mixer.size() as u64 && place.slot >= 0 {
        let effects = &song.mixer.as_slice()[place.part.a as usize].effects;
        if (place.slot as usize) < effects.size() && effects.as_slice()[place.slot as usize].kind == EffectKind::Plugin {
            return Some(&effects.as_slice()[place.slot as usize].plugin);
        }
    }
    None
}

// Who uses a plugin played by `by`: the part and its owner (for the host's "used by" list).
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub place: Place,
    pub owner: u32,
    pub id: String,
}

pub fn uses(song: &Song, by: u32, session: &dyn LiveSession) -> Vec<Use> {
    let mut out = Vec::new();
    for_each_ref_const(song, |r, place| {
        if by != 0 && r.played_by == by {
            out.push(Use { place, owner: session.owner_of(&place.part, song), id: r.id.clone() });
        }
    });
    out
}

// --- the host's rules --------------------------------------------------------------------------

// What a guest's proposal may say about hosted plugins, applied to its carrier before the authority
// judges it: a reference played by someone can only be played by the host; it carries no state
// and clean values.
pub fn sanitize(carrier: &mut Song, host_tag: u32) {
    for_each_ref(carrier, |r, _| {
        if r.played_by == 0 {
            r.values.clear(); // (values only mean something on a hosted plugin)
            return;
        }
        r.played_by = host_tag;
        r.state = Default::default();
        r.foreign = ForeignPlugin::default();
        clean_values(r);
    });
}

// How many hosted parameter values the patch changes against `confirmed` (what the limiter counts).
pub fn value_edits(confirmed: &Song, patch: &Patch) -> i32 {
    let mut edits = 0;
    let changed: BTreeSet<Key> = patch.changed.iter().copied().collect();
    for_each_ref_const(&patch.carrier, |r, place| {
        if r.played_by == 0 || !changed.contains(&place.part) {
            return;
        }
        match ref_at_const(confirmed, &place) {
            None => edits += r.values.len() as i32, // (a new hosted plugin: what it starts with)
            Some(old) => {
                if old.id != r.id {
                    edits += r.values.len() as i32;
                } else {
                    for &(i, v) in &r.values {
                        if value_of(old, i, -1.0) != v {
                            edits += 1;
                        }
                    }
                }
            }
        }
    });
    edits
}

#[derive(Clone, Copy, Debug, Default)]
struct Bucket {
    tokens: f64,
    at_ms: f64,
    used: bool,
}

// Parameter edits are rate-limited per guest: a bucket of `burst` value changes refilled at `per_second`.
#[derive(Clone, Debug)]
pub struct Limiter {
    rate: f64,
    capacity: f64,
    buckets: BTreeMap<u32, Bucket>,
}

impl Limiter {
    pub fn new(per_second: f64, burst: f64) -> Self {
        Self { rate: per_second, capacity: burst, buckets: BTreeMap::new() }
    }
    // Whether `edits` value changes by `tag` at `now_ms` are within the limit (they are counted when they are).
    pub fn allow(&mut self, tag: u32, now_ms: f64, edits: i32) -> bool {
        if edits <= 0 {
            return true;
        }
        let b = self.buckets.entry(tag).or_default();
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

impl Default for Limiter {
    fn default() -> Self {
        Self::new(40.0, 120.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    value: f32,
    written_ms: f64, // (-1: not written yet)
    tries: i32,
}

// The guest's parameter editor writes through this: slider moves are collected and written to the
// song a few times a second (never one edit per mouse move), and a value the session then undid -
// the host's render landed on the same channel at that moment, so the edit was refused as a
// conflict - is written again while it is fresh.
#[derive(Clone, Debug)]
pub struct Outbox {
    interval: f64,
    retry: f64,
    max_tries: i32,
    last_write_ms: f64,
    wanted: BTreeMap<i32, Entry>,
}

impl Outbox {
    pub fn new(every_ms: f64, retry_ms: f64, tries: i32) -> Self {
        Self { interval: every_ms, retry: retry_ms, max_tries: tries, last_write_ms: -1.0e12, wanted: BTreeMap::new() }
    }
    pub fn set(&mut self, index: i32, value: f32, _now_ms: f64) {
        self.wanted.insert(index, Entry { value: unit(value), written_ms: -1.0, tries: 0 });
    }
    // What the editor shows for a parameter while its value is on the way (None: what the song has).
    pub fn showing(&self, index: i32) -> Option<f32> {
        self.wanted.get(&index).map(|e| e.value)
    }
    // The values to write now, given what the song has (empty: nothing, or too soon after the last
    // write). Values that arrived, and values tried `tries` times, are forgotten.
    pub fn due(&mut self, r: &PluginRef, now_ms: f64) -> Vec<(i32, f32)> {
        let mut kept = BTreeMap::new();
        for (index, e) in std::mem::take(&mut self.wanted) {
            let arrived = e.written_ms >= 0.0 && value_of(r, index, -1.0) == e.value;
            // (arrived and not undone for a while: done; tried enough: the session's value stands)
            if (arrived && now_ms - e.written_ms >= self.retry * 2.0)
                || (!arrived && e.tries >= self.max_tries && now_ms - e.written_ms >= self.retry)
            {
                continue;
            }
            kept.insert(index, e);
        }
        self.wanted = kept;
        let mut out = Vec::new();
        if now_ms - self.last_write_ms < self.interval {
            return out;
        }
        for (index, e) in self.wanted.iter_mut() {
            if value_of(r, *index, -1.0) == e.value {
                continue;
            }
            if e.written_ms >= 0.0 && now_ms - e.written_ms < self.retry {
                continue; // (written a moment ago: the host's answer may still be on its way)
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
    pub fn empty(&self) -> bool {
        self.wanted.is_empty()
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new(200.0, 700.0, 5)
    }
}

// Of the parts someone needs (`needed`), the ones participant `me` renders FOR THEIR OWNERS: parts of
// other people in which every plugin missing elsewhere is played by `me`, shared right now (`shared`
// by plugin id) and installed here (`missing`).
pub fn to_render(
    song: &Song,
    needed: &BTreeSet<Key>,
    me: u32,
    missing: &dyn Fn(&PluginRef) -> bool,
    shared: &dyn Fn(&str) -> bool,
    session: &dyn LiveSession,
    stand_ins: &dyn StandIns,
) -> Vec<Key> {
    let mut out = Vec::new();
    if me == 0 {
        return out;
    }
    let here = session.unplayable(song, missing);
    for k in needed {
        if here.contains(k) || session.owner_of(k, song) == me {
            continue; // (a plugin of it is not here, or it is this participant's own)
        }
        let mut refs: Vec<&PluginRef> = Vec::new();
        match k.kind {
            Kind::Channel => {
                for c in song.channels.as_slice() {
                    if c.uid == k.a && c.uid != 0 {
                        stand_ins.plugins_of_channel(c, &mut refs);
                    }
                }
            }
            Kind::Insert => {
                if k.a > 0 && k.a < song.mixer.size() as u64 {
                    stand_ins.plugins_of_insert(&song.mixer.as_slice()[k.a as usize], &mut refs);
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

// The session is over: nobody plays anything for anyone any more. Clears `played_by` (and, with
// `values`, the values: the host captures the plugin's real state first; a guest keeps the audio
// stand-ins only).
pub fn end_session(song: &mut Song, values: bool) {
    for_each_ref(song, |r, _| {
        r.played_by = 0;
        if values {
            r.values.clear();
        }
    });
}

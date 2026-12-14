//! Saving a copy of a project for an older LYNX. Slice of `src/engine/ProjectDowngrade.cpp` (round 190hq, B20).
//!
//! A .lynx keeps format version 1, so an older release reads a newer file and skips what it does not know. A copy for
//! an older release is made step by step from the newest format down: what the release cannot hold is flattened into
//! something it can or dropped, and each change is listed as a `Loss`.
//!
//! This slice has the document value, the release list, `copy_name` and the Notes-window step `item_notes_for_0132`
//! (round 190tj, issue #358). The step chain and the `for_release` driver need the project document of `lynx-app`
//! (`ProjectFile::fromJson` / `toJson`) and are not here; see PORTING.md.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use lynx_core::song::channel::{InstrumentKind, CHANNEL_PITCH_PARAM};
use lynx_core::song::mixer::MAX_EFFECT_SLOTS;

mod chain;

/// The releases a copy can be saved for, newest first.
pub const RELEASES: &[&str] = &["0.1.33", "0.1.32", "0.1.31", "0.1.30", "0.1.28", "0.1.27"];

/// One thing the copy loses or changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    /// An English UI string, with an optional "{0}" filled by `detail`.
    pub text: &'static str,
    pub detail: String,
    /// The copy may sound different there; else only the view, a setting or an editing aid is lost.
    pub sound: bool,
}

/// The copy of a project for one release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copy {
    pub ok: bool,
    /// An unknown release, or "not a project".
    pub error: String,
    /// The copy, as the release reads it.
    pub json: String,
    pub lost: Vec<Loss>,
}

/// A JSON value of a project document, keeping an object's member order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Object(o) => o.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    pub fn remove(&mut self, key: &str) -> Option<Json> {
        match self {
            Json::Object(o) => o.iter().position(|(k, _)| k == key).map(|i| o.remove(i).1),
            _ => None,
        }
    }
    pub fn set(&mut self, key: &str, value: Json) {
        if let Json::Object(o) = self {
            if let Some(slot) = o.iter_mut().find(|(k, _)| k == key) {
                slot.1 = value;
            } else {
                o.push((key.to_owned(), value));
            }
        }
    }
    pub fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }
    pub fn as_object(&self) -> Option<&Vec<(String, Json)>> {
        if let Json::Object(o) = self { Some(o) } else { None }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Vec<(String, Json)>> {
        if let Json::Object(o) = self { Some(o) } else { None }
    }
    pub fn as_array(&self) -> Option<&Vec<Json>> {
        if let Json::Array(a) = self { Some(a) } else { None }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Json>> {
        if let Json::Array(a) = self { Some(a) } else { None }
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Json::String(s) = self { Some(s) } else { None }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            Json::Number(n) => Some(*n != 0.0),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(n) => Some(*n as i64),
            Json::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            Json::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Parses a document; `None` when it is not valid JSON.
    pub fn parse(text: &str) -> Option<Json> {
        let mut p = Parser { s: text.as_bytes(), i: 0 };
        let v = p.value()?;
        p.ws();
        if p.i == p.s.len() { Some(v) } else { None }
    }

    /// Serializes it, compactly (objects in their order).
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 9.0e15 {
                    let _ = write!(out, "{}", *n as i64);
                } else {
                    let _ = write!(out, "{n}");
                }
            }
            Json::String(s) => write_string(out, s),
            Json::Array(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.write(out);
                }
                out.push(']');
            }
            Json::Object(o) => {
                out.push('{');
                for (i, (k, v)) in o.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(out, k);
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn eat(&mut self, b: u8) -> bool {
        self.ws();
        if self.i < self.s.len() && self.s[self.i] == b {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn literal(&mut self, text: &[u8], v: Json) -> Option<Json> {
        if self.s.get(self.i..self.i + text.len()) == Some(text) {
            self.i += text.len();
            Some(v)
        } else {
            None
        }
    }
    fn value(&mut self) -> Option<Json> {
        self.ws();
        match *self.s.get(self.i)? {
            b'n' => self.literal(b"null", Json::Null),
            b't' => self.literal(b"true", Json::Bool(true)),
            b'f' => self.literal(b"false", Json::Bool(false)),
            b'"' => self.string().map(Json::String),
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                if self.eat(b']') {
                    return Some(Json::Array(a));
                }
                loop {
                    a.push(self.value()?);
                    if self.eat(b']') {
                        return Some(Json::Array(a));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut o = Vec::new();
                if self.eat(b'}') {
                    return Some(Json::Object(o));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    o.push((k, self.value()?));
                    if self.eat(b'}') {
                        return Some(Json::Object(o));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }
    fn number(&mut self) -> Option<Json> {
        let start = self.i;
        if self.s.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse::<f64>().ok().map(Json::Number)
    }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let b = *self.s.get(self.i)?;
            self.i += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
                        }
                        _ => return None,
                    }
                }
                _ => {
                    // one UTF-8 character: take its whole sequence
                    let len = if b < 0x80 { 1 } else if b >> 5 == 0b110 { 2 } else if b >> 4 == 0b1110 { 3 } else { 4 };
                    let from = self.i - 1;
                    self.i = from + len;
                    out.push_str(std::str::from_utf8(self.s.get(from..self.i)?).ok()?);
                }
            }
        }
    }
}

/// Drops a key from an object, true when it was there.
fn drop_key(o: &mut Json, key: &str) -> bool {
    o.remove(key).is_some()
}

/// Drops the rows of an array member, counting them.
fn drop_rows(o: &mut Json, key: &str, count: &mut i32) {
    if let Some(rows) = o.get(key).and_then(Json::as_array) {
        *count += rows.len() as i32;
    }
    drop_key(o, key);
}

/// Round 190tj (issue #358): drops the Notes window's per-item notes (tracks, inserts, markers, clips) from a 0.1.33
/// project's root with one Loss; the project notes (FL's Comments) stay.
pub fn item_notes_for_0132(root: &mut Json, lost: &mut Vec<Loss>) {
    let mut count = 0i32;
    if root.as_object().is_none() {
        return;
    }
    drop_rows(root, "playlistTrackNotes", &mut count);
    drop_rows(root, "playlistClipNotes", &mut count);
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        for m in mixer.iter_mut() {
            if m.as_object().is_some() && drop_key(m, "notes") {
                count += 1;
            }
        }
    }
    if let Some(arrangements) = root.get_mut("arrangements").and_then(Json::as_array_mut) {
        for a in arrangements.iter_mut() {
            if a.as_object().is_some() {
                drop_rows(a, "markerNotes", &mut count);
                drop_rows(a, "playlistClipNotes", &mut count);
            }
        }
    }
    if let Some(rows) = root.get_mut("playlistTrackVersions").and_then(Json::as_array_mut) {
        for r in rows.iter_mut() {
            if let Some(versions) = r.get_mut("versions").and_then(Json::as_array_mut) {
                for v in versions.iter_mut() {
                    if v.as_object().is_some() {
                        drop_rows(v, "playlistClipNotes", &mut count);
                    }
                }
            }
        }
    }
    if count > 0 {
        lost.push(Loss {
            text: "{0} note(s) of the Notes window on Playlist tracks, Mixer inserts, markers and clips are left out (the project notes are kept)",
            detail: count.to_string(),
            sound: false,
        });
    }
}


/// core/NoLength.h's rule for a saved channel: 1 = no "off" (a LYNX Sampler / audio clip channel that is no FL plugin
/// stand-in), 2 = one step (a Layer), 0 = the generator rule.
pub fn no_length_rule_of(channel: &Json) -> i32 {
    let Some(Json::String(kind)) = channel.get("instrument") else {
        return 0;
    };
    if kind == "layer" {
        return 2;
    }
    let fl_velocity_law = matches!(
        channel.get("samplerSettings").and_then(|s| s.get("flVelocityLaw")),
        Some(Json::Bool(true))
    );
    if (kind == "sampler" || kind == "audioClip") && !channel.has("flOrigin") && !fl_velocity_law {
        return 1;
    }
    0
}

/// The LYNX drum a channel kind names ("kick", "snare", "clap", "hat"), else none.
pub fn lynx_drum_kind(kind: &str) -> Option<InstrumentKind> {
    match kind {
        "kick" => Some(InstrumentKind::Kick),
        "snare" => Some(InstrumentKind::Snare),
        "clap" => Some(InstrumentKind::Clap),
        "hat" => Some(InstrumentKind::Hat),
        _ => None,
    }
}

/// "<name> (for LYNX 0.1.27)": the copy's suggested file name, without extension.
pub fn copy_name(project_name: &str, release: &str) -> String {
    format!("{} (for LYNX {release})", if project_name.is_empty() { "Untitled" } else { project_name })
}

fn channel_name(c: &Json, index: usize) -> String {
    let name = c.get("name").and_then(Json::as_str).unwrap_or("");
    if !name.is_empty() { format!("\"{name}\"") } else { format!("#{}", index + 1) }
}

fn insert_name_from_slice(mixer: &[Json], track: usize) -> String {
    let name = mixer.get(track).and_then(|m| m.get("name")).and_then(Json::as_str).unwrap_or("");
    if name.is_empty() { format!("#{track}") } else { format!("#{track} \"{name}\"") }
}

/// "a, b, c" (at most four, then ", …").
fn list_of(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(4).map(String::as_str).collect();
    if names.len() > 4 {
        format!("{}, \u{2026}", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

fn add_once(list: &mut Vec<String>, item: String) {
    if !list.iter().any(|x| x == &item) {
        list.push(item);
    }
}

fn for_each_channel_mut(root: &mut Json, mut f: impl FnMut(&mut Json, usize)) {
    if let Some(channels) = root.get_mut("channels").and_then(Json::as_array_mut) {
        for (i, c) in channels.iter_mut().enumerate() {
            if c.as_object().is_some() {
                f(c, i);
            }
        }
    }
}

/// Every clip array of the project: the Playlist, the stored arrangements, the clip grid's slots.
fn for_each_clip_mut(root: &mut Json, mut f: impl FnMut(&mut Vec<Json>)) {
    let mut apply = |clips: Option<&mut Vec<Json>>| {
        if let Some(a) = clips {
            for c in a.iter_mut() {
                if let Some(fields) = c.as_array_mut() {
                    f(fields);
                }
            }
        }
    };
    apply(root.get_mut("playlist").and_then(Json::as_array_mut));
    if let Some(arrangements) = root.get_mut("arrangements").and_then(Json::as_array_mut) {
        for a in arrangements.iter_mut() {
            apply(a.get_mut("clips").and_then(Json::as_array_mut));
        }
    }
    if let Some(slots) = root.get_mut("clipGrid").and_then(|g| g.get_mut("clips")).and_then(Json::as_array_mut) {
        for s in slots.iter_mut() {
            apply(s.get_mut("clip").and_then(Json::as_array_mut));
        }
    }
}

fn is_effect_obj(v: &Json) -> bool {
    v.get("kind").and_then(Json::as_str).is_some()
        && v.get("params").and_then(Json::as_array).is_some()
}

fn walk_effects_mut(v: &mut Json, where_: &str, f: &mut impl FnMut(&mut Json, &str)) {
    match v {
        Json::Array(a) => {
            for item in a.iter_mut() {
                walk_effects_mut(item, where_, f);
            }
        }
        Json::Object(o) => {
            if o.iter().any(|(k, val)| k == "kind" && val.as_str().is_some())
                && o.iter().any(|(k, val)| k == "params" && val.as_array().is_some())
            {
                f(v, where_);
            }
            if let Some(o) = v.as_object_mut() {
                for (_, val) in o.iter_mut() {
                    walk_effects_mut(val, "Patcher", f);
                }
            }
        }
        _ => {}
    }
}

/// Every effect object below `root` (the mixer's slots, a Patcher's nodes, a rack's branches).
fn for_each_effect_mut(root: &mut Json, mut f: impl FnMut(&mut Json, &str)) {
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        let names: Vec<String> = (0..mixer.len()).map(|t| insert_name_from_slice(mixer, t)).collect();
        for (t, track) in mixer.iter_mut().enumerate() {
            let where_ = &names[t];
            if let Some(fx) = track.get_mut("effects").and_then(Json::as_array_mut) {
                for e in fx.iter_mut() {
                    if is_effect_obj(e) {
                        f(e, where_);
                    }
                    if let Some(o) = e.as_object_mut() {
                        for (_, val) in o.iter_mut() {
                            walk_effects_mut(val, "Patcher", &mut f);
                        }
                    }
                }
            }
        }
    }
    if let Some(channels) = root.get_mut("channels").and_then(Json::as_array_mut) {
        for c in channels.iter_mut() {
            if let Some(o) = c.as_object_mut() {
                for (_, val) in o.iter_mut() {
                    walk_effects_mut(val, "Patcher", &mut f);
                }
            }
        }
    }
}

fn flatten_unknown_effect(e: &mut Json, kinds: &[&str]) -> bool {
    let Some(kind) = e.get("kind").and_then(Json::as_str) else {
        return false;
    };
    if !kinds.contains(&kind) {
        return false;
    }
    let mut replacement = vec![
        ("kind".to_owned(), Json::String("utility".to_owned())),
        ("on".to_owned(), Json::Bool(false)),
    ];
    for keep in ["row", "sidechain", "sidechain2"] {
        if let Some(v) = e.get(keep) {
            replacement.push((keep.to_owned(), v.clone()));
        }
    }
    *e = Json::Object(replacement);
    true
}

fn flatten_nested(v: &mut Json, count: &mut i32, kinds: &[&str]) {
    match v {
        Json::Array(a) => {
            for item in a.iter_mut() {
                flatten_nested(item, count, kinds);
            }
        }
        Json::Object(o) => {
            for (name, val) in o.iter_mut() {
                if val.as_object().is_some()
                    && (name == "effect" || name == "head")
                    && flatten_unknown_effect(val, kinds)
                {
                    *count += 1;
                    continue;
                }
                if (name == "chain" || name == "effects")
                    && let Some(list) = val.as_array_mut()
                {
                    for item in list.iter_mut() {
                        if flatten_unknown_effect(item, kinds) {
                            *count += 1;
                        }
                    }
                }
                flatten_nested(val, count, kinds);
            }
        }
        _ => {}
    }
}

fn is_slot_target(t: &Json, track: i32, slot: i32) -> bool {
    let Some(a) = t.as_array() else {
        return false;
    };
    if a.len() < 4 {
        return false;
    }
    let Some(kind) = a[0].as_str() else {
        return false;
    };
    (kind == "effectParam" || kind == "effectMix")
        && a[1].as_i64() == Some(i64::from(track))
        && a[2].as_i64() == Some(i64::from(slot))
}

fn detach_targets(v: &mut Json, track: i32, slot: i32) {
    match v {
        Json::Array(a) => {
            for item in a.iter_mut() {
                detach_targets(item, track, slot);
            }
        }
        Json::Object(o) => {
            for (name, val) in o.iter_mut() {
                if name == "target" && is_slot_target(val, track, slot)
                    && let Some(a) = val.as_array_mut()
                {
                    a[0] = Json::String("none".to_owned());
                }
                if name == "links"
                    && let Some(links) = val.as_array_mut()
                {
                    for l in links.iter_mut() {
                        if is_slot_target(l, track, slot)
                            && let Some(a) = l.as_array_mut()
                        {
                            a[0] = Json::String("none".to_owned());
                        }
                    }
                }
                detach_targets(val, track, slot);
            }
        }
        _ => {}
    }
}

/// Every slot of `kinds` (mixer inserts, Patchers, racks) becomes a switched-off Utility; their automation is detached
/// and one loss line names where they were.
fn flatten_effects(root: &mut Json, kinds: &[&str], loss: &'static str, lost: &mut Vec<Loss>) {
    let mut where_list = Vec::new();
    let mut to_detach = Vec::new();
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        let names: Vec<String> = (0..mixer.len()).map(|t| insert_name_from_slice(mixer, t)).collect();
        for (t, track) in mixer.iter_mut().enumerate() {
            if let Some(fx) = track.get_mut("effects").and_then(Json::as_array_mut) {
                for (s, slot) in fx.iter_mut().enumerate() {
                    if flatten_unknown_effect(slot, kinds) {
                        where_list.push(format!("{} \u{203a} {}", names[t], s + 1));
                        to_detach.push((t as i32, s as i32));
                    }
                }
            }
        }
    }
    for (t, s) in to_detach {
        detach_targets(root, t, s);
    }
    let mut nested = 0i32;
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        for t in mixer.iter_mut() {
            if let Some(fx) = t.get_mut("effects").and_then(Json::as_array_mut) {
                for e in fx.iter_mut() {
                    flatten_nested(e, &mut nested, kinds);
                }
            }
        }
    }
    if let Some(channels) = root.get_mut("channels").and_then(Json::as_array_mut) {
        for c in channels.iter_mut() {
            flatten_nested(c, &mut nested, kinds);
        }
    }
    if nested > 0 {
        where_list.push(format!("{nested} \u{00d7} Patcher"));
    }
    if !where_list.is_empty() {
        lost.push(Loss { text: loss, detail: list_of(&where_list), sound: true });
    }
}

fn own_data_sets(root: &Json, lost: &mut Vec<Loss>) {
    fn walk(v: &Json, depth: usize, names: &mut Vec<String>) {
        if depth > 64 {
            return;
        }
        match v {
            Json::Array(list) => {
                for item in list {
                    walk(item, depth + 1, names);
                }
            }
            Json::Object(o) => {
                let has_instrument = o.iter().any(|(k, _)| k == "instrument");
                let is_own = o
                    .iter()
                    .find(|(k, _)| k == "sample")
                    .and_then(|(_, val)| val.as_str())
                    .is_some_and(|s| s.starts_with("lynxdata:"));
                if has_instrument && is_own {
                    let name = o.iter().find(|(k, _)| k == "name").and_then(|(_, val)| val.as_str()).unwrap_or("");
                    add_once(names, name.to_owned());
                }
                for (_, val) in o {
                    if matches!(val, Json::Object(_) | Json::Array(_)) {
                        walk(val, depth + 1, names);
                    }
                }
            }
            _ => {}
        }
    }
    let mut names = Vec::new();
    if let Some(ch) = root.get("channels") {
        walk(ch, 0, &mut names);
    }
    if let Some(mx) = root.get("mixer") {
        walk(mx, 0, &mut names);
    }
    if !names.is_empty() {
        lost.push(Loss {
            text: "These channels play LYNX SHARE's own data set; this release needs FL Studio's files for their engine and plays them silent: {0}",
            detail: list_of(&names),
            sound: true,
        });
    }
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in s.as_bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let v = val(b)?;
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHA[((triple >> 18) & 0x3F) as usize] as char);
        out.push(ALPHA[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { ALPHA[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHA[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}

const DW_LYNX_ZONE_RECORD: u32 = 0x4C59;

struct DwNode {
    id: u32,
    body: Vec<u8>,
    kids: Vec<DwNode>,
    container: bool,
}

struct DwDoc {
    version: u32,
    top: Vec<DwNode>,
}

fn read_dw_list(bytes: &[u8], depth: usize) -> Option<Vec<DwNode>> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o < bytes.len() {
        if bytes.len() - o < 12 {
            return None;
        }
        let id = u32::from_le_bytes(bytes[o..o + 4].try_into().ok()?);
        let size = u64::from_le_bytes(bytes[o + 4..o + 12].try_into().ok()?);
        let rem = (bytes.len() - o - 12) as u64;
        if size > rem {
            return None;
        }
        let size = size as usize;
        let body = &bytes[o + 12..o + 12 + size];
        let container = (depth == 0 && id == 1) || (depth == 1 && id == 3);
        let node = if container {
            DwNode { id, body: Vec::new(), kids: read_dw_list(body, depth + 1)?, container: true }
        } else {
            DwNode { id, body: body.to_vec(), kids: Vec::new(), container: false }
        };
        out.push(node);
        o += 12 + size;
    }
    Some(out)
}

fn read_dw_doc(state: &[u8]) -> Option<DwDoc> {
    if state.len() < 4 {
        return None;
    }
    let version = u32::from_le_bytes(state[0..4].try_into().ok()?);
    if !(36..=38).contains(&version) {
        return None;
    }
    let top = read_dw_list(&state[4..], 0)?;
    Some(DwDoc { version, top })
}

fn write_dw_node(node: &DwNode, out: &mut Vec<u8>) {
    let at = out.len();
    out.resize(at + 12, 0);
    out[at..at + 4].copy_from_slice(&node.id.to_le_bytes());
    if node.container {
        for k in &node.kids {
            write_dw_node(k, out);
        }
    } else {
        out.extend_from_slice(&node.body);
    }
    let size = (out.len() - at - 12) as u64;
    out[at + 4..at + 12].copy_from_slice(&size.to_le_bytes());
}

fn write_dw_doc(doc: &DwDoc) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&doc.version.to_le_bytes());
    for n in &doc.top {
        write_dw_node(n, &mut out);
    }
    out
}

fn strip_dw_lynx_zone_records(nodes: &mut Vec<DwNode>) -> usize {
    let mut removed = 0usize;
    for n in nodes.iter_mut() {
        if n.container {
            let before = n.kids.len();
            if n.id == 3 {
                n.kids.retain(|k| k.container || k.id != DW_LYNX_ZONE_RECORD);
            }
            removed += before - n.kids.len();
            removed += strip_dw_lynx_zone_records(&mut n.kids);
        }
    }
    removed
}

const LYNX_DRUM_PARAM_COUNT: usize = 10;

/// (index, low, high, default) for LYNX's Kick, Snare, Clap and Hat (`core/LynxDrums.cpp`).
fn lynx_drum_params(kind: InstrumentKind) -> &'static [(usize, f32, f32, f32)] {
    match kind {
        InstrumentKind::Kick => &[
            (0, 30.0, 1000.0, 155.0),
            (1, 20.0, 400.0, 45.0),
            (2, 5.0, 1000.0, 80.0),
            (3, 20.0, 4000.0, 450.0),
            (4, 0.0, 200.0, 100.0),
        ],
        InstrumentKind::Snare => &[
            (0, 60.0, 2000.0, 240.0),
            (1, 40.0, 1000.0, 180.0),
            (2, 5.0, 500.0, 30.0),
            (3, 20.0, 2000.0, 220.0),
            (4, 0.0, 200.0, 100.0),
            (5, 0.0, 100.0, 50.0),
            (6, 0.0, 100.0, 70.0),
            (7, 1.0, 95.0, 15.0),
        ],
        InstrumentKind::Clap => &[
            (3, 20.0, 2000.0, 300.0),
            (4, 0.0, 200.0, 100.0),
            (7, 1.0, 95.0, 15.0),
            (8, 1.0, 8.0, 3.0),
            (9, 2.0, 40.0, 10.0),
        ],
        InstrumentKind::Hat => &[
            (3, 10.0, 1500.0, 60.0),
            (4, 0.0, 200.0, 100.0),
            (7, 1.0, 95.0, 15.0),
        ],
        _ => &[],
    }
}

/// 0.1.34 -> 0.1.33 step (`toRelease0133` in `ProjectDowngrade.cpp`).
pub fn to_release_0133(root: &mut Json, lost: &mut Vec<Loss>) {
    flatten_effects(
        root,
        &["diptych"],
        "Diptych (the dimension chorus) is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})",
        lost,
    );
}

/// 0.1.33 -> 0.1.32 step (`toRelease0132` in `ProjectDowngrade.cpp`).
pub fn to_release_0132(root: &mut Json, lost: &mut Vec<Loss>) {
    if root.as_object().is_none() {
        return;
    }
    own_data_sets(root, lost);

    // round 190uf: draft lengths (no line: the same sound)
    if let Some(patterns) = root.get_mut("patterns").and_then(Json::as_array_mut) {
        for p in patterns.iter_mut() {
            if p.as_object().is_some() && drop_key(p, "draftLength") {
                let has_notes = p.get("notes").and_then(Json::as_array).is_some_and(|a| !a.is_empty());
                let has_steps = p.get("autoNotes").and_then(Json::as_array).is_some_and(|a| !a.is_empty());
                if has_notes || has_steps {
                    p.remove("length");
                }
            }
        }
    }

    // round 190so: pinned Playlist tracks
    if drop_key(root, "playlistTracksPinned") {
        lost.push(Loss {
            text: "Pinned Playlist tracks scroll with the other tracks in this release",
            detail: String::new(),
            sound: false,
        });
    }

    // round 190tc: index 26 of a clip (FL's "Show ghost notes" off)
    {
        let mut ghosts = false;
        for_each_clip_mut(root, |fields| {
            if fields.len() > 26 {
                ghosts = ghosts || fields[26].as_bool().unwrap_or(false);
                fields.truncate(26);
            }
        });
        if ghosts {
            lost.push(Loss {
                text: "\"Show ghost notes\" is on again for every Playlist track in this release",
                detail: String::new(),
                sound: false,
            });
        }
    }

    // round 190tc: the slots' own names
    {
        let mut named = Vec::new();
        for_each_effect_mut(root, |e, where_| {
            if e.get("title").and_then(Json::as_str).is_some_and(|s| !s.is_empty()) {
                add_once(&mut named, where_.to_owned());
            }
            drop_key(e, "title");
        });
        if !named.is_empty() {
            lost.push(Loss {
                text: "Effect slots show their plugin's name, not the name given to the slot: {0}",
                detail: list_of(&named),
                sound: false,
            });
        }
    }

    // round 190tc: notes of no length on Sampler / audio clip / Layer channels
    {
        let mut sampled = 0i32;
        let channels = root.get("channels").and_then(Json::as_array).cloned().unwrap_or_default();
        if let Some(patterns) = root.get_mut("patterns").and_then(Json::as_array_mut) {
            for p in patterns.iter_mut() {
                let Some(held) = p.get("heldNotes").and_then(Json::as_array).cloned() else {
                    continue;
                };
                let notes = p.get("notes").and_then(Json::as_array);
                let mut kept = Vec::new();
                for at in &held {
                    let note = at
                        .as_i64()
                        .and_then(|idx| usize::try_from(idx).ok())
                        .and_then(|idx| notes.and_then(|n| n.get(idx)))
                        .and_then(Json::as_array);
                    let rule = note
                        .and_then(|n| n.get(2))
                        .and_then(Json::as_i64)
                        .and_then(|ch| usize::try_from(ch).ok())
                        .and_then(|ch| channels.get(ch))
                        .map_or(0, no_length_rule_of);
                    if rule == 0 {
                        kept.push(at.clone());
                    } else if rule == 1 && !note.is_some_and(|n| n.get(8).and_then(Json::as_bool).unwrap_or(false)) {
                        sampled += 1;
                    }
                }
                if kept.len() != held.len() {
                    if kept.is_empty() {
                        p.remove("heldNotes");
                    } else {
                        p.set("heldNotes", Json::Array(kept));
                    }
                }
            }
        }
        if sampled > 0 {
            lost.push(Loss {
                text: "{0} FL step note(s) on Sampler and audio clip channels end after one step (FL lets them sound on)",
                detail: sampled.to_string(),
                sound: true,
            });
        }
    }

    // round 190sx: LYNX's DirectWave zone record (0x4C59)
    {
        fn walk_dw(v: &mut Json, depth: usize, zoned: &mut Vec<String>) {
            if depth > 64 {
                return;
            }
            match v {
                Json::Array(list) => {
                    for item in list.iter_mut() {
                        walk_dw(item, depth + 1, zoned);
                    }
                }
                Json::Object(o) => {
                    let is_dw = o.iter().any(|(k, val)| k == "instrument" && val.as_str() == Some("directwave"));
                    let state_str = o.iter().find(|(k, _)| k == "pluginState").and_then(|(_, val)| val.as_str()).map(str::to_owned);
                    if is_dw
                        && let Some(encoded) = state_str
                        && let Some(bytes) = base64_decode(&encoded)
                        && let Some(mut doc) = read_dw_doc(&bytes)
                        && strip_dw_lynx_zone_records(&mut doc.top) > 0
                    {
                        let state = write_dw_doc(&doc);
                        let name = o.iter().find(|(k, _)| k == "name").and_then(|(_, val)| val.as_str()).unwrap_or("").to_owned();
                        if let Some((_, val)) = o.iter_mut().find(|(k, _)| k == "pluginState") {
                            *val = Json::String(base64_encode(&state));
                        }
                        add_once(zoned, name);
                    }
                    for (_, val) in o.iter_mut() {
                        if matches!(val, Json::Object(_) | Json::Array(_)) {
                            walk_dw(val, depth + 1, zoned);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut zoned = Vec::new();
        if let Some(ch) = root.get_mut("channels") {
            walk_dw(ch, 0, &mut zoned);
        }
        if let Some(mx) = root.get_mut("mixer") {
            walk_dw(mx, 0, &mut zoned);
        }
        if !zoned.is_empty() {
            lost.push(Loss {
                text: "DirectWave zones imported as release samples or key switches play as plain zones on note-on: {0}",
                detail: list_of(&zoned),
                sound: true,
            });
        }
    }

    // round 190sy: LYNX's Kick, Snare, Clap and Hat knobs (kept)
    {
        let mut tuned = Vec::new();
        let mut targeted = Vec::new();
        let mut drums: BTreeMap<i64, String> = BTreeMap::new();
        for_each_channel_mut(root, |c, i| {
            let kind_str = c.get("instrument").and_then(Json::as_str).unwrap_or("");
            let Some(kind) = lynx_drum_kind(kind_str) else {
                return;
            };
            let name = channel_name(c, i);
            drums.insert(i as i64, name.clone());
            let model_params: Vec<f32> = c
                .get("modelParams")
                .and_then(Json::as_str)
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|t| t.parse::<f32>().ok())
                .collect();
            for &(idx, low, high, def) in lynx_drum_params(kind) {
                let val = model_params
                    .get(idx)
                    .copied()
                    .filter(|v| v.is_finite())
                    .map_or(def, |v| v.clamp(low, high));
                if val != def {
                    add_once(&mut tuned, name.clone());
                    break;
                }
            }
        });
        if !drums.is_empty() {
            fn walk_targets(v: &Json, depth: usize, drums: &BTreeMap<i64, String>, targeted: &mut Vec<String>) {
                if depth > 64 {
                    return;
                }
                match v {
                    Json::Array(list) => {
                        if list.len() == 4
                            && list[0].as_str() == Some("channelParam")
                            && let Some(ch) = list[1].as_i64()
                            && let Some(name) = drums.get(&ch)
                            && let Some(p) = list[3].as_i64()
                            && (0..LYNX_DRUM_PARAM_COUNT as i64).contains(&p)
                        {
                            add_once(targeted, name.clone());
                        }
                        for item in list {
                            if matches!(item, Json::Object(_) | Json::Array(_)) {
                                walk_targets(item, depth + 1, drums, targeted);
                            }
                        }
                    }
                    Json::Object(o) => {
                        for (_, val) in o {
                            if matches!(val, Json::Object(_) | Json::Array(_)) {
                                walk_targets(val, depth + 1, drums, targeted);
                            }
                        }
                    }
                    _ => {}
                }
            }
            walk_targets(root, 0, &drums, &mut targeted);
        }
        if !tuned.is_empty() {
            lost.push(Loss {
                text: "LYNX's Kick, Snare, Clap and Hat play their default sound in this release (the knob settings are kept for a newer LYNX): {0}",
                detail: list_of(&tuned),
                sound: true,
            });
        }
        if !targeted.is_empty() {
            lost.push(Loss {
                text: "Automation and links on the Kick, Snare, Clap and Hat knobs do nothing in this release: {0}",
                detail: list_of(&targeted),
                sound: true,
            });
        }
    }

    // round 190ti: Slicex master knobs (2..7) and channel PITCH knob automation
    {
        let mut slicex = BTreeSet::new();
        for_each_channel_mut(root, |c, i| {
            if c.get("instrument").and_then(Json::as_str) == Some("slicex") {
                slicex.insert(i as i64);
            }
        });
        let mut clips = Vec::new();
        if let Some(automations) = root.get("automations").and_then(Json::as_array) {
            for a in automations {
                if let Some(t) = a.get("target").and_then(Json::as_array)
                    && t.len() >= 4
                    && t[0].as_str() == Some("channelParam")
                    && t[1].as_i64().is_some_and(|ch| slicex.contains(&ch))
                    && t[3].as_i64().is_some_and(|p| (2..=7).contains(&p) || p == i64::from(CHANNEL_PITCH_PARAM))
                {
                    let name = a.get("name").and_then(Json::as_str).unwrap_or("");
                    add_once(&mut clips, name.to_owned());
                }
            }
        }
        if !clips.is_empty() {
            lost.push(Loss {
                text: "Automation of Slicex's master knobs (level, randomness, LFO, pitch, Mod X / Y) and of a Slicex channel's PITCH knob does nothing in this release: {0}",
                detail: list_of(&clips),
                sound: true,
            });
        }
    }

    // round 190tj: Notes window's per-item notes
    item_notes_for_0132(root, lost);

    // round 190to: FL's per-insert effects switch ("effectsOn": false)
    {
        let mut off = Vec::new();
        if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
            let names: Vec<String> = (0..mixer.len()).map(|t| insert_name_from_slice(mixer, t)).collect();
            for (t, m) in mixer.iter_mut().enumerate() {
                if m.as_object().is_some() && m.has("effectsOn") {
                    if !m.get("effectsOn").and_then(Json::as_bool).unwrap_or(false) {
                        if let Some(fx) = m.get_mut("effects").and_then(Json::as_array_mut) {
                            for e in fx.iter_mut() {
                                if e.as_object().is_some() {
                                    e.set("on", Json::Bool(false));
                                }
                            }
                        }
                        add_once(&mut off, names[t].clone());
                    }
                    drop_key(m, "effectsOn");
                }
            }
        }
        if !off.is_empty() {
            lost.push(Loss {
                text: "Inserts with their effects switched off have every effect slot switched off instead (each slot's own switch is not kept): {0}",
                detail: list_of(&off),
                sound: false,
            });
        }
    }
}

/// `juce::var::toString` for the values a project document holds.
fn var_to_string(v: &Json) -> String {
    match v {
        Json::Null => String::new(),
        Json::Bool(b) => (if *b { "1" } else { "0" }).to_owned(),
        Json::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        Json::String(s) => s.clone(),
        Json::Array(_) | Json::Object(_) => v.to_text(),
    }
}

// --- the Kilohearts and 3x Osc constants the 0.1.31 step reads -----------------------------------
// `src/core/KiloheartsDsp.h`: the law code in [12] (× 64) and the normalized value at [13].
const KHS_LAW_PARAM: usize = 12;
const KHS_VALUE_PARAM: usize = 13;
// Law values (their enum indices); the code in [12] is what `khs_law_of` reads.
const KHS_RING_MOD: i64 = 1; // code 8
const KHS_FLANGER: i64 = 15; // code 50
const KHS_DUAL_DELAY: i64 = 16; // code 51
const KHS_ENSEMBLE2: i64 = 17; // code 52
const KHS_RING_MOD2: i64 = 18; // code 53
const KHS_FORMANT: i64 = 19; // code 54
const KHS_DELAY: i64 = 20; // code 55
const KHS_CLIPPER: i64 = 21; // code 56

fn khs_law_of(v: f64) -> i64 {
    let c = (v * 64.0).round() as i64;
    if (8..=40).contains(&c) && c % 8 == 0 {
        c / 8
    } else if (41..=56).contains(&c) {
        6 + c - 41
    } else {
        0
    }
}

fn khs_law_code(law: i64) -> i64 {
    if law <= 5 { 8 * law } else { 41 + (law - 6) }
}

fn khs_law_value(law: i64) -> f64 {
    khs_law_code(law) as f64 / 64.0
}

fn khs_ring_hz_value(hz: f64) -> f64 {
    ((hz.max(1e-3) / 10.0).ln() / 2048.0_f64.ln()).clamp(0.0, 1.0)
}

// `src/core/ThreeOsc.cpp`: FL's ProcessParam ranges of a desktop 3x Osc. A target FL has a range for is one it
// automates.
fn threeosc_fl_range(k: i64) -> (i64, i64) {
    if (0..=20).contains(&k) {
        if k == 20 {
            return (0, 64);
        }
        const OSC: [(i64, i64); 7] =
            [(-64, 64), (0, 6), (-24, 24), (-100, 100), (-64, 64), (-50, 50), (0, 128)];
        return OSC[(k % 7) as usize];
    }
    if (24..=107).contains(&k) {
        let e = (k - 23) / 17;
        let i = (k - 23) % 17;
        let amount = if e == 0 { (-64, 64) } else if e == 4 { (-2400, 2400) } else { (-128, 128) };
        return match i {
            0 => (0, 0),
            1 => (0, 1),
            6 => (0, 128),
            8 | 11 => amount,
            12 => (200, 65536),
            13 => (0, 2),
            14..=16 => (-128, 128),
            _ => (100, 65536),
        };
    }
    if k == 110 || k == 111 {
        return (0, 256);
    }
    if k == 113 {
        return (0, 7);
    }
    (0, 0)
}

fn threeosc_is_fl_target(k: i64) -> bool {
    let (lo, hi) = threeosc_fl_range(k);
    hi > lo
}

/// 0.1.32 -> 0.1.31 step (`toRelease0131` in `ProjectDowngrade.cpp`).
pub fn to_release_0131(root: &mut Json, lost: &mut Vec<Loss>) {
    slots_for_0131(root, lost);
    note_repeats_for_0131(root, lost);

    // round 190py: (a) FL's channel PITCH knob as an automation target; (b) a desktop 3x Osc follows FL's
    // automation of its parameters from ChannelDef::engineRev 4 on, which 0.1.31 ignores.
    {
        let mut pitch_clips = Vec::new();
        let mut osc_clips = Vec::new();
        let mut osc_channels = BTreeSet::new();
        for_each_channel_mut(root, |c, i| {
            if c.get("instrument").and_then(Json::as_str) == Some("threeosc")
                && c.get("engineRev").and_then(Json::as_i64).unwrap_or(0) >= 4
            {
                osc_channels.insert(i as i64);
            }
        });
        let is_pitch = |t: &Json| {
            t.as_array().is_some_and(|a| {
                a.len() >= 4 && a[0].as_str() == Some("channelParam") && a[3].as_i64() == Some(i64::from(CHANNEL_PITCH_PARAM))
            })
        };
        let is_osc = |t: &Json| {
            t.as_array().is_some_and(|a| {
                a.len() >= 4
                    && a[0].as_str() == Some("channelParam")
                    && a[1].as_i64().is_some_and(|ch| osc_channels.contains(&ch))
                    && a[3].as_i64().is_some_and(threeosc_is_fl_target)
            })
        };
        if let Some(automations) = root.get("automations").and_then(Json::as_array) {
            for a in automations {
                if let Some(t) = a.get("target") {
                    if is_pitch(t) {
                        add_once(&mut pitch_clips, a.get("name").map(var_to_string).unwrap_or_default());
                    }
                    if is_osc(t) {
                        add_once(&mut osc_clips, a.get("name").map(var_to_string).unwrap_or_default());
                    }
                }
            }
        }
        if let Some(patterns) = root.get("patterns").and_then(Json::as_array) {
            for p in patterns {
                if let Some(lanes) = p.get("events").and_then(Json::as_array) {
                    for l in lanes {
                        if let Some(t) = l.get("target") {
                            if is_pitch(t) {
                                add_once(&mut pitch_clips, p.get("name").map(var_to_string).unwrap_or_default());
                            }
                            if is_osc(t) {
                                add_once(&mut osc_clips, p.get("name").map(var_to_string).unwrap_or_default());
                            }
                        }
                    }
                }
            }
        }
        if !pitch_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of a channel's Pitch knob does nothing in this release: {0}",
                detail: list_of(&pitch_clips),
                sound: true,
            });
        }
        if !osc_clips.is_empty() {
            lost.push(Loss {
                text: "Automation of 3x Osc's parameters does nothing in this release: {0}",
                detail: list_of(&osc_clips),
                sound: true,
            });
        }
    }

    // round 190py: Effector's Kilohearts laws 50 Flanger, 51 Dual Delay, 52 Ensemble.
    {
        let mut ensemble = Vec::new();
        let mut flanger_delay = Vec::new();
        for_each_effect_mut(root, |e, where_| {
            let Some(params) = e.get("params").and_then(Json::as_array) else {
                return;
            };
            if e.get("kind").and_then(Json::as_str) != Some("effector") || params.len() <= KHS_LAW_PARAM {
                return;
            }
            let law = khs_law_of(params[KHS_LAW_PARAM].as_f64().unwrap_or(0.0));
            if law != KHS_FLANGER && law != KHS_DUAL_DELAY && law != KHS_ENSEMBLE2 {
                return;
            }
            add_once(if law == KHS_ENSEMBLE2 { &mut ensemble } else { &mut flanger_delay }, where_.to_owned());
            if let Some(params) = e.get_mut("params").and_then(Json::as_array_mut) {
                params.truncate(KHS_LAW_PARAM);
            }
        });
        if !ensemble.is_empty() {
            lost.push(Loss {
                text: "Effector's newer Kilohearts laws (the Comb Filter, Chorus, Trance Gate, Phaser, Distortion, Bitcrush, Frequency Shifter and Ensemble stand-ins) play Effector's own algorithm: {0}",
                detail: list_of(&ensemble),
                sound: true,
            });
        }
        if !flanger_delay.is_empty() {
            lost.push(Loss {
                text: "Effector's Kilohearts Flanger and Dual Delay laws (the kHs Flanger and kHs Dual Delay stand-ins) play Effector's own Flanger and Delay: {0}",
                detail: list_of(&flanger_delay),
                sound: true,
            });
        }
    }

    // round 190qo (issue #271), ChannelDef::engineRev 5: slide notes move velocity and pan on FL natives, the
    // SoundFont plays FL's velocity curve, BooBass plays the note's velocity.
    {
        const SLIDING: &[&str] =
            &["soundfont", "dx10", "beepmap", "granulizer", "fruitkick", "wavetraveller", "boobass", "patcher"];
        let mut rev5: BTreeMap<i64, (String, String)> = BTreeMap::new();
        for_each_channel_mut(root, |c, i| {
            let kind = c.get("instrument").and_then(Json::as_str).unwrap_or("").to_owned();
            if SLIDING.contains(&kind.as_str()) && c.get("engineRev").and_then(Json::as_i64).unwrap_or(0) >= 5 {
                rev5.insert(i as i64, (kind, c.get("name").map(var_to_string).unwrap_or_default()));
            }
        });
        let mut slides = Vec::new();
        let mut fonts = Vec::new();
        let mut boobass = Vec::new();
        if !rev5.is_empty() {
            if let Some(patterns) = root.get("patterns").and_then(Json::as_array) {
                for p in patterns {
                    let Some(notes) = p.get("notes").and_then(Json::as_array) else {
                        continue;
                    };
                    for n in notes {
                        let Some(f) = n.as_array() else { continue };
                        if f.len() <= 4 {
                            continue;
                        }
                        let Some((kind, name)) = rev5.get(&f[2].as_i64().unwrap_or(0)) else {
                            continue;
                        };
                        let other_velocity = (f[4].as_f64().unwrap_or(0.0) - 0.78125).abs() > 0.001;
                        if f.len() > 8 && f[8].as_bool().unwrap_or(false) {
                            add_once(&mut slides, name.clone());
                        }
                        if other_velocity && kind == "soundfont" {
                            add_once(&mut fonts, name.clone());
                        }
                        if other_velocity && kind == "boobass" {
                            add_once(&mut boobass, name.clone());
                        }
                    }
                }
            }
        }
        if !slides.is_empty() {
            lost.push(Loss {
                text: "Slide notes move only the pitch on these channels in this release, not the velocity and pan: {0}",
                detail: list_of(&slides),
                sound: true,
            });
        }
        if !fonts.is_empty() {
            lost.push(Loss {
                text: "SoundFont channels play low velocities much quieter in this release (the older velocity curve): {0}",
                detail: list_of(&fonts),
                sound: true,
            });
        }
        if !boobass.is_empty() {
            lost.push(Loss {
                text: "BooBass plays every note at full level in this release, whatever its velocity: {0}",
                detail: list_of(&boobass),
                sound: true,
            });
        }
    }

    // round 190qz: a Peak Controller (EffectSlot::engineRev 3) or Envelope Controller (ChannelDef::engineRev 6)
    // leaves its links' targets at their own values until it sends its first value; 0.1.31 sends 0 from the start.
    // The slots are written at revision 2 (the channels at 3 below), so the copy plays the same in newer LYNX.
    {
        let mut controllers = Vec::new();
        if let Some(automations) = root.get("automations").and_then(Json::as_array) {
            for a in automations {
                let Some(src) = a.get("source").and_then(Json::as_array) else {
                    continue;
                };
                if src.len() < 4 {
                    continue;
                }
                let track = src[0].as_i64().unwrap_or(0);
                let slot = src[1].as_i64().unwrap_or(0);
                let channel = src[3].as_i64().unwrap_or(0);
                if channel >= 0 {
                    if let Some(c) = root
                        .get("channels")
                        .and_then(Json::as_array)
                        .and_then(|chs| chs.get(channel as usize))
                    {
                        if c.get("instrument").and_then(Json::as_str) == Some("controller")
                            && c.get("engineRev").and_then(Json::as_i64).unwrap_or(0) >= 6
                        {
                            add_once(&mut controllers, channel_name(c, channel as usize));
                        }
                    }
                } else if track >= 0 && slot >= 0 {
                    let e = root
                        .get("mixer")
                        .and_then(Json::as_array)
                        .and_then(|m| m.get(track as usize))
                        .and_then(|t| t.get("effects"))
                        .and_then(Json::as_array)
                        .and_then(|fx| fx.get(slot as usize));
                    if let Some(e) = e {
                        if e.get("kind").and_then(Json::as_str) == Some("peakController")
                            && e.get("engineRev").and_then(Json::as_i64).unwrap_or(0) >= 3
                        {
                            let mixer = root.get("mixer").and_then(Json::as_array).map(Vec::as_slice).unwrap_or(&[]);
                            add_once(&mut controllers, insert_name_from_slice(mixer, track as usize));
                        }
                    }
                }
            }
        }
        if !controllers.is_empty() {
            lost.push(Loss {
                text: "Peak and Envelope Controller links set their targets from the start in this release, before the controller has sent a value: {0}",
                detail: list_of(&controllers),
                sound: true,
            });
        }
        for_each_effect_mut(root, |e, _where| {
            if e.get("engineRev").and_then(Json::as_i64).is_some_and(|v| v > 2) {
                e.set("engineRev", Json::Number(2.0));
            }
        });
    }

    // round 190qz-khs: laws 53 … 56 (0.1.31 reads codes up to 49; 50 … 52 are cut above)
    {
        let mut khs = Vec::new();
        for_each_effect_mut(root, |e, where_| {
            let Some(params) = e.get("params").and_then(Json::as_array) else {
                return;
            };
            if e.get("kind").and_then(Json::as_str) != Some("effector") || params.len() <= KHS_LAW_PARAM {
                return;
            }
            let law = khs_law_of(params[KHS_LAW_PARAM].as_f64().unwrap_or(0.0));
            if law != KHS_RING_MOD2 && law != KHS_FORMANT && law != KHS_DELAY && law != KHS_CLIPPER {
                return;
            }
            add_once(&mut khs, where_.to_owned());
            if law == KHS_RING_MOD2 && params.len() > KHS_VALUE_PARAM {
                let hz = params[KHS_VALUE_PARAM].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) * 32768.0;
                if let Some(params) = e.get_mut("params").and_then(Json::as_array_mut) {
                    params[KHS_LAW_PARAM] = Json::Number(khs_law_value(KHS_RING_MOD));
                    params[KHS_VALUE_PARAM] = Json::Number(khs_ring_hz_value(hz));
                }
                return;
            }
            if let Some(params) = e.get_mut("params").and_then(Json::as_array_mut) {
                params.truncate(KHS_LAW_PARAM);
            }
        });
        if !khs.is_empty() {
            lost.push(Loss {
                text: "Effector's newer Kilohearts laws (the kHs Ring Mod's oversampled path; the kHs Formant Filter, kHs Delay and kHs Clipper stand-ins) play the earlier Ring Mod law and Effector's own Vowel, Delay and Distort: {0}",
                detail: list_of(&khs),
                sound: true,
            });
        }
    }

    for_each_channel_mut(root, |c, _i| {
        if c.get("engineRev").and_then(Json::as_i64).is_some_and(|v| v > 3) {
            c.set("engineRev", Json::Number(3.0));
        }
    });
}

/// 0.1.31 -> 0.1.30 step, the Piano roll's key markers (`keyMarkersFor0130` in `ProjectDowngrade.cpp`): the keys
/// go, the marker names stay.
pub fn key_markers_for_0130(root: &mut Json, lost: &mut Vec<Loss>) {
    let mut key_markers = 0i32;
    if let Some(patterns) = root.get_mut("patterns").and_then(Json::as_array_mut) {
        for p in patterns.iter_mut() {
            if p.as_object().is_none() {
                continue;
            }
            if let Some(keys) = p.get("markerKeys").and_then(Json::as_array) {
                key_markers += keys.len() as i32;
            }
            drop_key(p, "markerKeys");
        }
    }
    if key_markers > 0 {
        lost.push(Loss {
            text: "{0} key marker(s) in the Piano roll keep their names but not their keys (the rows show the Piano roll's own scale)",
            detail: key_markers.to_string(),
            sound: false,
        });
    }
}

/// 0.1.31 -> 0.1.30 step, JSFX (`jsfxFor0130` in `ProjectDowngrade.cpp`, round 190pj / issue #241): 0.1.30 has no
/// JSFX format, so a JSFX slot becomes empty (a switched-off Utility on an insert, an empty Sampler on a channel).
pub fn jsfx_for_0130(root: &mut Json, lost: &mut Vec<Loss>) {
    let is_jsfx = |plugin: &Json| plugin.get("id").and_then(Json::as_str).is_some_and(|id| id.starts_with("JSFX-"));
    fn empty(e: &mut Json) {
        e.set("kind", Json::String("utility".to_owned()));
        e.set("on", Json::Bool(false));
        e.set("params", Json::Array(Vec::new()));
        for gone in ["plugin", "mix", "engineRev", "displayView", "abOther", "abB", "ara"] {
            drop_key(e, gone);
        }
    }
    let mut where_list = Vec::new();
    let mut to_detach = Vec::new();
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        let names: Vec<String> = (0..mixer.len()).map(|t| insert_name_from_slice(mixer, t)).collect();
        for (t, track) in mixer.iter_mut().enumerate() {
            if let Some(fx) = track.get_mut("effects").and_then(Json::as_array_mut) {
                for (s, e) in fx.iter_mut().enumerate() {
                    if e.get("kind").and_then(Json::as_str) == Some("plugin")
                        && e.get("plugin").is_some_and(|p| is_jsfx(p))
                    {
                        add_once(&mut where_list, format!("{} \u{203a} {}", names[t], s + 1));
                        empty(e);
                        to_detach.push((t as i32, s as i32));
                    }
                }
            }
        }
    }
    for (t, s) in to_detach {
        detach_targets(root, t, s);
    }
    // inside Patchers and racks (the mixer's own slots are done above)
    for_each_effect_mut(root, |e, in_| {
        if e.get("kind").and_then(Json::as_str) == Some("plugin") && e.get("plugin").is_some_and(|p| is_jsfx(p)) {
            add_once(&mut where_list, in_.to_owned());
            empty(e);
        }
    });
    for_each_channel_mut(root, |c, i| {
        if c.get("instrument").and_then(Json::as_str) != Some("plugin") || !c.get("plugin").is_some_and(|p| is_jsfx(p)) {
            return;
        }
        add_once(&mut where_list, channel_name(c, i));
        c.set("instrument", Json::String("sampler".to_owned()));
        drop_key(c, "plugin");
        drop_key(c, "pluginState");
        drop_key(c, "samplePath");
    });
    if !where_list.is_empty() {
        lost.push(Loss {
            text: "JSFX scripts are not in this release: their slots become empty (a switched-off Utility on an insert, an empty Sampler on a channel): {0}",
            detail: list_of(&where_list),
            sound: true,
        });
    }
}

/// 0.1.32 -> 0.1.31 step, the note part (`noteRepeatsFor0131` in `ProjectDowngrade.cpp`): a note's ratchets become
/// their strikes as notes of their own, and a Condition (which 0.1.31 cannot keep) is dropped.
pub fn note_repeats_for_0131(root: &mut Json, lost: &mut Vec<Loss>) {
    use lynx_core::song::noterepeat::{for_each_strike, strike_gain, strike_velocity, MAX_RATCHETS};
    use lynx_core::song::note::Note;

    let mut ratcheted = 0i32;
    let mut conditioned = 0i32;
    if let Some(patterns) = root.get_mut("patterns").and_then(Json::as_array_mut) {
        for p in patterns.iter_mut() {
            let Some(notes) = p.get_mut("notes").and_then(Json::as_array_mut) else {
                continue;
            };
            let mut split = false;
            let mut out = Vec::new();
            for mut n in notes.drain(..) {
                let Some(fields) = n.as_array_mut() else {
                    out.push(n);
                    continue;
                };
                if fields.len() <= 21 {
                    out.push(n);
                    continue;
                }
                let ratchets = fields[21].as_i64().unwrap_or(0).clamp(0, i64::from(MAX_RATCHETS)) as i32;
                let bend = fields.get(22).and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let condition = fields.get(23).and_then(Json::as_i64).unwrap_or(0) as i32;
                let cycle = fields.get(24).and_then(Json::as_i64).unwrap_or(0) as i32;
                if condition != 0 || cycle > 1 {
                    conditioned += 1;
                }
                fields.truncate(21);
                let start = fields[0].as_i64().unwrap_or(0);
                let length = fields[1].as_i64().unwrap_or(0);
                if ratchets <= 1 || fields[20].as_i64().unwrap_or(0) != 0 || length < i64::from(ratchets) {
                    out.push(n);
                    continue;
                }
                ratcheted += 1;
                split = true;
                let shape = Note { ratchets, ratchet_velocity: bend, ..Note::default() };
                let velocity = fields[4].as_f64().unwrap_or(0.0) as f32;
                let original_velocity = fields[4].clone();
                for_each_strike(
                    &shape,
                    start,
                    length,
                    |at, strike_length, k| {
                        let mut strike = Json::Array(fields.clone());
                        let f = strike.as_array_mut().unwrap();
                        f[0] = Json::Number(at as f64);
                        f[1] = Json::Number(strike_length as f64);
                        let v = strike_velocity(velocity, strike_gain(&shape, k, ratchets));
                        f[4] = if v == velocity {
                            original_velocity.clone()
                        } else {
                            Json::Number((v * 1000.0).round() as i64 as f64 / 1000.0)
                        };
                        out.push(strike);
                    },
                    4096,
                    -1,
                );
            }
            if split {
                out.sort_by(|a, b| {
                    let at = |v: &Json| v.as_array().and_then(|f| f.first()).and_then(Json::as_i64).unwrap_or(0);
                    at(a).cmp(&at(b))
                });
            }
            // Without a split the array keeps its order and the notes' own truncation, as the C++ edits in place.
            *notes = out;
        }
    }
    if ratcheted > 0 {
        lost.push(Loss {
            text: "{0} note(s) with ratchets become their strikes as notes of their own (the sound is the same)",
            detail: ratcheted.to_string(),
            sound: false,
        });
    }
    if conditioned > 0 {
        lost.push(Loss {
            text: "{0} note(s) with a Condition (first pass, fill, cycle) play on every pass in this release",
            detail: conditioned.to_string(),
            sound: true,
        });
    }
}

/// 0.1.32 -> 0.1.31 step, the slot part (`slotsFor0131` in `ProjectDowngrade.cpp`): a 0.1.31 insert holds 10
/// effect slots, so the effects in the rows past 10 are left out and their automation is detached.
pub fn slots_for_0131(root: &mut Json, lost: &mut Vec<Loss>) {
    const OLD_SLOTS: usize = 10;
    let mut where_list = Vec::new();
    let mut to_detach = Vec::new();
    if let Some(mixer) = root.get_mut("mixer").and_then(Json::as_array_mut) {
        let names: Vec<String> = (0..mixer.len()).map(|t| insert_name_from_slice(mixer, t)).collect();
        for (t, track) in mixer.iter_mut().enumerate() {
            if track.as_object().is_none() {
                continue;
            }
            drop_key(track, "slotRows");
            let Some(fx) = track.get_mut("effects").and_then(Json::as_array_mut) else {
                continue;
            };
            // the rows as LYNX places them (core/MixerOps.cpp effectRows): rising, an effect without a row follows
            // the one before; never past the last slot
            let n = fx.len();
            let mut rows = vec![0i32; n];
            let mut previous = -1i32;
            for (i, effect) in fx.iter().enumerate() {
                let wanted = if effect.as_object().is_some() {
                    effect.get("row").and_then(Json::as_i64).map_or(-1, |r| r as i32)
                } else {
                    -1
                };
                previous = if wanted > previous { wanted } else { previous + 1 };
                rows[i] = previous;
            }
            for i in (0..n).rev() {
                rows[i] = rows[i].min(if i == n - 1 { MAX_EFFECT_SLOTS as i32 - 1 } else { rows[i + 1] - 1 });
            }
            let mut keep = n;
            for i in 0..n {
                if rows[i] >= OLD_SLOTS as i32 {
                    keep = i;
                    break;
                }
            }
            for i in keep..n {
                where_list.push(format!("{} \u{203a} {}", names[t], rows[i] + 1));
                to_detach.push((t as i32, i as i32));
            }
            fx.truncate(keep);
        }
    }
    for (t, s) in to_detach {
        detach_targets(root, t, s);
    }
    if !where_list.is_empty() {
        lost.push(Loss {
            text: "This release holds 10 effect slots per insert: the effects in the slots past 10 are left out: {0}",
            detail: list_of(&where_list),
            sound: true,
        });
    }
}

/// 0.1.28 -> 0.1.27 step (`toRelease0127` in `ProjectDowngrade.cpp`).
pub fn to_release_0127(root: &mut Json, lost: &mut Vec<Loss>) {
    if root.as_object().is_none() {
        return;
    }

    // the effect 0.1.28 added (Anvil Bus, round 190fk)
    flatten_effects(
        root,
        &["anvilBus"],
        "Anvil Bus is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})",
        lost,
    );

    // channels
    {
        let mut cut = Vec::new();
        let mut pads = Vec::new();
        let mut warp = Vec::new();
        let mut frozen = Vec::new();
        let mut beats = Vec::new();
        let mut soundfonts = Vec::new();
        let mut scales = false;
        for_each_channel_mut(root, |c, i| {
            let name = channel_name(c, i);
            let cut_others = drop_key(c, "cutOthersOnly");
            let cut_end = drop_key(c, "cutAtNoteEnd");
            if cut_others | cut_end {
                cut.push(name.clone());
            }
            scales = drop_key(c, "editorScale") || scales;
            if drop_key(c, "simplePad") {
                pads.push(name.clone());
            }
            if drop_key(c, "trackFreeze") {
                frozen.push(name.clone());
            }
            if let Some(sampler) = c.get_mut("samplerSettings").and_then(Json::as_object_mut) {
                if let Some(pos) = sampler.iter().position(|(k, _)| k == "warpModes") {
                    sampler.remove(pos);
                    warp.push(name.clone());
                }
                let stretch = sampler.iter().find(|(k, _)| k == "stretchMethod").and_then(|(_, v)| v.as_i64());
                if stretch == Some(3) {
                    beats.push(name.clone());
                }
            }
            if c.get("instrument").and_then(Json::as_str) == Some("soundfont") {
                soundfonts.push(name);
            }
        });
        if !cut.is_empty() {
            lost.push(Loss {
                text: "Cut group modes (\"Cut others only\", \"Cut at the note's end\"): {0}",
                detail: list_of(&cut),
                sound: true,
            });
        }
        if !pads.is_empty() {
            lost.push(Loss {
                text: "Simple workflow pad settings (mode, tone, release, group): {0}",
                detail: list_of(&pads),
                sound: true,
            });
        }
        if !warp.is_empty() {
            lost.push(Loss {
                text: "Warp mode settings (Preserve, loop mode, grain sizes) go back to their defaults: {0}",
                detail: list_of(&warp),
                sound: true,
            });
        }
        if !frozen.is_empty() {
            lost.push(Loss {
                text: "Freeze Track: these channels play live again (the same sound, more CPU): {0}",
                detail: list_of(&frozen),
                sound: false,
            });
        }
        if scales {
            lost.push(Loss { text: "Plugin window sizes (Scale)", detail: String::new(), sound: false });
        }
        if drop_key(root, "beatsLaw190gx") && !beats.is_empty() {
            lost.push(Loss {
                text: "Beats warping uses this release's older (Classic) law: {0}",
                detail: list_of(&beats),
                sound: true,
            });
        }
        if drop_key(root, "sfModBase190he") && !soundfonts.is_empty() {
            lost.push(Loss {
                text: "Soundfont modulation knobs centre at this release's older value: {0}",
                detail: list_of(&soundfonts),
                sound: true,
            });
        }
    }

    // clips: index 24 (a Playlist clip's groove, round 190fm) and 25 (its envelopes, round 190gi) are new
    {
        let mut grooves = 0i32;
        let mut envelopes = 0i32;
        for_each_clip_mut(root, |clip| {
            if clip.len() > 24 && clip[24].as_i64().unwrap_or(0) != 0 {
                grooves += 1;
            }
            if clip.len() > 25 && clip[25].as_i64().unwrap_or(0) >= 0 {
                envelopes += 1;
            }
            if clip.len() > 24 {
                clip.truncate(24);
            }
        });
        if drop_key(root, "clipEnvelopes") && envelopes > 0 {
            lost.push(Loss {
                text: "{0} audio clip envelope(s): those clips play at their own level and pan",
                detail: envelopes.to_string(),
                sound: true,
            });
        }
        if grooves > 0 {
            lost.push(Loss {
                text: "{0} Playlist clip groove(s): those clips play straight",
                detail: grooves.to_string(),
                sound: true,
            });
        }
    }

    // automation clips with several target links (round 190gw): 0.1.27 drives the first one, 1:1
    {
        let mut linked = Vec::new();
        if let Some(automations) = root.get_mut("automations").and_then(Json::as_array_mut) {
            for a in automations.iter_mut() {
                if a.as_object().is_none() {
                    continue;
                }
                let links = a.get("links").cloned().unwrap_or(Json::Null);
                let link_items = links.as_array();
                let formula = link_items
                    .and_then(|l| l.first())
                    .and_then(Json::as_array)
                    .and_then(|l| l.get(4))
                    .map(var_to_string)
                    .unwrap_or_default();
                let link_count = link_items.map_or(0, Vec::len);
                if drop_key(a, "links") && (link_count > 1 || !formula.is_empty()) {
                    let name = a.get("name").map(var_to_string).unwrap_or_default();
                    linked.push(format!("\"{name}\""));
                }
            }
        }
        if !linked.is_empty() {
            lost.push(Loss {
                text: "Automation clips with several targets or a formula drive only their first target, 1:1: {0}",
                detail: list_of(&linked),
                sound: true,
            });
        }
    }

    // the song
    if let Some(unit) = root.get("beatUnit").and_then(Json::as_i64) {
        drop_key(root, "beatUnit");
        lost.push(Loss {
            text: "The time signature's beat unit: n/{0} becomes n/4",
            detail: unit.to_string(),
            sound: true,
        });
    }
    if drop_key(root, "linkTracksToMixer") {
        lost.push(Loss {
            text: "\"Link Playlist tracks to mixer tracks\" (a setting)",
            detail: String::new(),
            sound: false,
        });
    }
    if drop_key(root, "midiGenerate") {
        lost.push(Loss { text: "MIDI generator settings", detail: String::new(), sound: false });
    }
    if drop_key(root, "playlistRowHeight") {
        lost.push(Loss { text: "The Playlist's row height", detail: String::new(), sound: false });
    }
}

/// Runs the downgrade steps for `"0.1.33"` or `"0.1.32"` on `project_json` and stamps `savedBy` / `copiedFrom`.
/// Returns an error for unknown releases or releases older than `"0.1.32"` (whose steps are not yet ported).
pub fn for_release_through_0132(project_json: &str, release: &str) -> Copy {
    if !RELEASES.contains(&release) {
        return Copy { error: format!("no such release: {release}"), ..Copy::default() };
    }
    if release != "0.1.33" && release != "0.1.32" {
        return Copy { error: format!("downgrade step for {release} is not ported yet"), ..Copy::default() };
    }
    let Some(mut root) = Json::parse(project_json) else {
        return Copy { error: "not a project".to_owned(), ..Copy::default() };
    };
    if root.as_object().is_none() {
        return Copy { error: "not a project".to_owned(), ..Copy::default() };
    }
    let from = root.get("savedBy").and_then(Json::as_str).unwrap_or("").to_owned();
    let mut lost = Vec::new();
    to_release_0133(&mut root, &mut lost);
    if release == "0.1.32" {
        to_release_0132(&mut root, &mut lost);
    }
    root.set("savedBy", Json::String(release.to_owned()));
    if !from.is_empty() {
        root.set("copiedFrom", Json::String(from));
    }
    Copy { ok: true, error: String::new(), json: root.to_text(), lost }
}

/// The full C++ chain: runs every step from the newest release down to `release` and stamps the
/// copy as that release's own file. This is `forRelease` in `ProjectDowngrade.cpp`.
pub fn for_release(project_json: &str, release: &str) -> Copy {
    chain::copy_for_release_json(project_json, release)
}

/// The releases `for_release` accepts, newest first (the C++ `steps` order).
pub fn releases() -> Vec<&'static str> {
    chain::releases()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Json {
        Json::Object(vec![
            (
                "playlistTrackNotes".into(),
                Json::Array(vec![Json::String("a".into()), Json::String("b".into())]),
            ),
            (
                "playlistClipNotes".into(),
                Json::Array(vec![Json::String("c".into())]),
            ),
            ("notes".into(), Json::String("the project notes".into())),
            (
                "mixer".into(),
                Json::Array(vec![
                    Json::Object(vec![("notes".into(), Json::String("insert note".into())), ("name".into(), Json::String("Master".into()))]),
                    Json::Object(vec![("name".into(), Json::String("Insert 1".into()))]),
                ]),
            ),
            (
                "arrangements".into(),
                Json::Array(vec![Json::Object(vec![
                    ("markerNotes".into(), Json::Array(vec![Json::String("m".into())])),
                    ("playlistClipNotes".into(), Json::Array(vec![Json::String("d".into()), Json::String("e".into())])),
                ])]),
            ),
            (
                "playlistTrackVersions".into(),
                Json::Array(vec![Json::Object(vec![(
                    "versions".into(),
                    Json::Array(vec![Json::Object(vec![(
                        "playlistClipNotes".into(),
                        Json::Array(vec![Json::String("f".into())]),
                    )])]),
                )])]),
            ),
        ])
    }

    #[test]
    fn item_notes_are_dropped_and_counted() {
        let mut root = doc();
        let mut lost = Vec::new();
        item_notes_for_0132(&mut root, &mut lost);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "8"); // 2 tracks + 1 clip + 1 insert + 1 marker + 2 arrangement clips + 1 version clip
        assert!(!lost[0].sound);
        assert!(!root.has("playlistTrackNotes") && !root.has("playlistClipNotes"));
        assert_eq!(root.get("notes").unwrap().as_str(), Some("the project notes"));
        assert!(!root.get("mixer").unwrap().as_array().unwrap()[0].has("notes"));
        assert_eq!(root.get("mixer").unwrap().as_array().unwrap()[0].get("name").unwrap().as_str(), Some("Master"));
        let arrangement = &root.get("arrangements").unwrap().as_array().unwrap()[0];
        assert!(!arrangement.has("markerNotes") && !arrangement.has("playlistClipNotes"));
        let version = &root.get("playlistTrackVersions").unwrap().as_array().unwrap()[0]
            .get("versions")
            .unwrap()
            .as_array()
            .unwrap()[0];
        assert!(!version.has("playlistClipNotes"));
    }

    #[test]
    fn nothing_to_lose_makes_no_line() {
        let mut root = Json::Object(vec![("mixer".into(), Json::Array(vec![Json::Object(vec![])]))]);
        let mut lost = Vec::new();
        item_notes_for_0132(&mut root, &mut lost);
        assert!(lost.is_empty());
    }


    // Real document: lynx-app writes a .lynx; the Notes-window step drops an arrangement's marker notes from it.
    #[test]
    fn item_notes_on_a_real_project_document() {
        use lynx_core::song::marker::Marker;
        use lynx_core::song::song::Song;
        let mut song = Song::make_default();
        song.info.comments = "the project notes".into();
        song.arrangements[0].markers.push(Marker { tick: 100, name: "A".into(), notes: "a marker note".into(), ..Default::default() });
        let text = lynx_app::project_file::to_json(&song, true);
        let mut root = Json::parse(&text).unwrap();
        let arrangement = &root.get("arrangements").unwrap().as_array().unwrap()[0];
        assert!(arrangement.has("markerNotes"));
        let mut lost = Vec::new();
        item_notes_for_0132(&mut root, &mut lost);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "1");
        assert!(!root.get("arrangements").unwrap().as_array().unwrap()[0].has("markerNotes"));
        assert_eq!(root.get("info").and_then(|i| i.get("comments")).and_then(Json::as_str), Some("the project notes"));
        // the document still loads in lynx-app
        assert!(lynx_app::project_file::from_json(&root.to_text()).is_ok());
    }

    #[test]
    fn no_length_rule_and_drum_kinds() {
        let channel = |members: Vec<(&str, Json)>| Json::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
        let text = |s: &str| Json::String(s.to_owned());
        assert_eq!(no_length_rule_of(&channel(vec![("instrument", text("layer"))])), 2);
        assert_eq!(no_length_rule_of(&channel(vec![("instrument", text("sampler"))])), 1);
        assert_eq!(no_length_rule_of(&channel(vec![("instrument", text("audioClip"))])), 1);
        assert_eq!(no_length_rule_of(&channel(vec![("instrument", text("sampler")), ("flOrigin", Json::Null)])), 0);
        assert_eq!(
            no_length_rule_of(&channel(vec![
                ("instrument", text("sampler")),
                ("samplerSettings", Json::Object(vec![("flVelocityLaw".into(), Json::Bool(true))]))
            ])),
            0
        );
        assert_eq!(no_length_rule_of(&channel(vec![("instrument", text("synth"))])), 0);
        assert_eq!(lynx_drum_kind("kick"), Some(InstrumentKind::Kick));
        assert_eq!(lynx_drum_kind("hat"), Some(InstrumentKind::Hat));
        assert_eq!(lynx_drum_kind("synth"), None);
    }
    #[test]
    fn names_and_releases() {
        assert_eq!(copy_name("Song", "0.1.27"), "Song (for LYNX 0.1.27)");
        assert_eq!(copy_name("", "0.1.32"), "Untitled (for LYNX 0.1.32)");
        assert_eq!(RELEASES.first(), Some(&"0.1.33"));
        assert_eq!(RELEASES.last(), Some(&"0.1.27"));
    }

    #[test]
    fn document_round_trip() {
        let text = r#"{"a":[1,2.5,true,null,"x\ny"],"b":{"c":-3e2},"s":"é"}"#;
        let v = Json::parse(text).unwrap();
        assert_eq!(v.get("b").unwrap().get("c"), Some(&Json::Number(-300.0)));
        assert_eq!(v.get("s").unwrap().as_str(), Some("é"));
        assert_eq!(Json::parse(&v.to_text()).unwrap(), v);
        assert!(Json::parse("{oops").is_none());
        assert!(Json::parse("1 2").is_none());
    }

    // Derived from src/Round190voCheck.inc: 0.1.34 -> 0.1.33 flattens Diptych into a switched-off Utility,
    // detaches its automation/links, and is idempotent when run again for 0.1.32.
    #[test]
    fn to_release_0133_flattens_diptych_and_detaches_automation() {
        let project = r#"{
            "savedBy": "0.1.34",
            "mixer": [
                {"name": "Master", "effects": []},
                {"name": "Lead", "effects": [
                    {"kind": "utility", "on": true, "params": [0.5]},
                    {"kind": "diptych", "on": true, "row": 1, "params": [0.2, 0.4]},
                    {"kind": "reverb", "on": true, "params": [0.1]}
                ]},
                {"name": "Pad", "effects": [
                    {"kind": "diptych", "on": true, "params": []},
                    {"kind": "utility", "on": true, "params": []},
                    {"kind": "diptych", "on": true, "params": []}
                ]},
                {"name": "Aux", "effects": [{"kind": "reverb", "on": true, "params": []}]}
            ],
            "automations": [
                {"name": "Diptych mix", "target": ["effectMix", 1, 1, 0]},
                {"name": "Reverb mix", "target": ["effectMix", 1, 2, 0]}
            ]
        }"#;
        let copy = for_release_through_0132(project, "0.1.33");
        assert!(copy.ok, "{}", copy.error);
        assert_eq!(copy.lost.len(), 1);
        assert!(copy.lost[0].text.starts_with("Diptych (the dimension chorus) is not in this release"));
        assert!(copy.lost[0].sound);
        assert!(!copy.json.contains("\"diptych\""));

        let root = Json::parse(&copy.json).unwrap();
        assert_eq!(root.get("savedBy").and_then(Json::as_str), Some("0.1.33"));
        assert_eq!(root.get("copiedFrom").and_then(Json::as_str), Some("0.1.34"));
        let fx1 = root.get("mixer").unwrap().as_array().unwrap()[1].get("effects").unwrap().as_array().unwrap();
        assert_eq!(fx1.len(), 3);
        assert_eq!(fx1[1].get("kind").and_then(Json::as_str), Some("utility"));
        assert_eq!(fx1[1].get("on").and_then(Json::as_bool), Some(false));
        assert_eq!(fx1[1].get("row").and_then(Json::as_i64), Some(1));
        assert_eq!(fx1[2].get("kind").and_then(Json::as_str), Some("reverb"));

        let autos = root.get("automations").unwrap().as_array().unwrap();
        assert_eq!(autos[0].get("target").unwrap().as_array().unwrap()[0].as_str(), Some("none"));
        assert_eq!(autos[1].get("target").unwrap().as_array().unwrap()[0].as_str(), Some("effectMix"));

        // Running 0.1.32 on the 0.1.33 copy produces no second Diptych loss
        let twice = for_release_through_0132(&copy.json, "0.1.32");
        assert!(twice.ok);
        assert!(!twice.lost.iter().any(|l| l.text.starts_with("Diptych")));
    }

    // Derived from src/Downgrade0132_190tfCheck.inc: 0.1.33 -> 0.1.32 handles all 0.1.33 additions.
    #[test]
    fn to_release_0132_handles_all_0133_additions() {
        // Build a minimal DirectWave state (version 38, program 1 -> zone 3 -> 0x4C59 record + 0x0002 record)
        let dw_state = write_dw_doc(&DwDoc {
            version: 38,
            top: vec![DwNode {
                id: 1,
                body: Vec::new(),
                container: true,
                kids: vec![DwNode {
                    id: 3,
                    body: Vec::new(),
                    container: true,
                    kids: vec![
                        DwNode { id: 2, body: vec![1, 2, 3], kids: Vec::new(), container: false },
                        DwNode { id: DW_LYNX_ZONE_RECORD, body: vec![9, 9], kids: Vec::new(), container: false },
                    ],
                }],
            }],
        });
        let dw_b64 = base64_encode(&dw_state);
        let mut clip_27 = vec![Json::Number(0.0); 26];
        clip_27.push(Json::Bool(true));

        let doc = Json::Object(vec![
            ("savedBy".into(), Json::String("0.1.33".into())),
            ("flAutomationPpq".into(), Json::Number(96.0)),
            ("playlistTracksPinned".into(), Json::Array(vec![Json::Number(0.0)])),
            ("playlistTrackNotes".into(), Json::Array(vec![Json::String("Track note".into())])),
            ("playlist".into(), Json::Array(vec![Json::Array(clip_27)])),
            (
                "channels".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("instrument".into(), Json::String("sampler".into())),
                        ("name".into(), Json::String("Sam".into())),
                    ]),
                    Json::Object(vec![
                        ("instrument".into(), Json::String("synth".into())),
                        ("name".into(), Json::String("Syn".into())),
                    ]),
                    Json::Object(vec![
                        ("instrument".into(), Json::String("directwave".into())),
                        ("name".into(), Json::String("DW".into())),
                        ("pluginState".into(), Json::String(dw_b64)),
                    ]),
                    Json::Object(vec![
                        ("instrument".into(), Json::String("kick".into())),
                        ("name".into(), Json::String("Kick".into())),
                        ("modelParams".into(), Json::String("200 45 80 450 100".into())),
                    ]),
                    Json::Object(vec![
                        ("instrument".into(), Json::String("slicex".into())),
                        ("name".into(), Json::String("Slx".into())),
                    ]),
                    Json::Object(vec![
                        ("instrument".into(), Json::String("bass".into())),
                        ("name".into(), Json::String("OwnBass".into())),
                        ("sample".into(), Json::String("lynxdata:bass/1".into())),
                    ]),
                ]),
            ),
            (
                "patterns".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Pat 1".into())),
                    ("draftLength".into(), Json::Number(1920.0)),
                    ("length".into(), Json::Number(1920.0)),
                    (
                        "notes".into(),
                        Json::Array(vec![
                            Json::Array(vec![Json::Number(0.0), Json::Number(60.0), Json::Number(0.0)]),
                            Json::Array(vec![Json::Number(0.0), Json::Number(60.0), Json::Number(1.0)]),
                        ]),
                    ),
                    ("heldNotes".into(), Json::Array(vec![Json::Number(0.0), Json::Number(1.0)])),
                ])]),
            ),
            (
                "mixer".into(),
                Json::Array(vec![
                    Json::Object(vec![("name".into(), Json::String("Master".into())), ("effects".into(), Json::Array(vec![]))]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Bus".into())),
                        ("effectsOn".into(), Json::Bool(false)),
                        (
                            "effects".into(),
                            Json::Array(vec![Json::Object(vec![
                                ("kind".into(), Json::String("utility".into())),
                                ("title".into(), Json::String("My Slot".into())),
                                ("on".into(), Json::Bool(true)),
                                ("params".into(), Json::Array(vec![])),
                            ])]),
                        ),
                    ]),
                ]),
            ),
            (
                "automations".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("name".into(), Json::String("Kick freq".into())),
                        ("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(3.0), Json::Number(0.0), Json::Number(0.0)])),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Slicex pitch".into())),
                        ("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(4.0), Json::Number(0.0), Json::Number(f64::from(CHANNEL_PITCH_PARAM))])),
                    ]),
                ]),
            ),
        ]);

        let copy = for_release_through_0132(&doc.to_text(), "0.1.32");
        assert!(copy.ok, "{}", copy.error);
        let expected_prefixes = [
            "These channels play LYNX SHARE's own data set",
            "Pinned Playlist tracks scroll with the other tracks",
            "\"Show ghost notes\" is on again for every Playlist track",
            "Effect slots show their plugin's name",
            "{0} FL step note(s) on Sampler and audio clip channels end after one step",
            "DirectWave zones imported as release samples or key switches play as plain zones",
            "LYNX's Kick, Snare, Clap and Hat play their default sound",
            "Automation and links on the Kick, Snare, Clap and Hat knobs",
            "{0} note(s) of the Notes window on Playlist tracks, Mixer inserts, markers and clips",
            "Automation of Slicex's master knobs",
            "Inserts with their effects switched off have every effect slot switched off instead",
        ];
        for prefix in expected_prefixes {
            let count = copy.lost.iter().filter(|l| l.text.starts_with(prefix)).count();
            assert_eq!(count, 1, "expected 1 loss starting with {prefix:?}, got {count}");
        }
        assert_eq!(copy.lost.len(), expected_prefixes.len());

        let root = Json::parse(&copy.json).unwrap();
        assert_eq!(root.get("savedBy").and_then(Json::as_str), Some("0.1.32"));
        assert_eq!(root.get("flAutomationPpq").and_then(Json::as_i64), Some(96));
        assert!(!root.has("playlistTracksPinned"));
        assert!(!root.has("playlistTrackNotes"));
        assert_eq!(root.get("playlist").unwrap().as_array().unwrap()[0].as_array().unwrap().len(), 26);

        let pat = &root.get("patterns").unwrap().as_array().unwrap()[0];
        assert!(!pat.has("draftLength"));
        assert!(!pat.has("length"));
        assert_eq!(pat.get("heldNotes").unwrap().as_array().unwrap(), &vec![Json::Number(1.0)]);

        let dw_out = base64_decode(root.get("channels").unwrap().as_array().unwrap()[2].get("pluginState").unwrap().as_str().unwrap()).unwrap();
        let dw_doc = read_dw_doc(&dw_out).unwrap();
        assert_eq!(dw_doc.top[0].kids[0].kids.len(), 1);
        assert_eq!(dw_doc.top[0].kids[0].kids[0].id, 2);

        let bus = &root.get("mixer").unwrap().as_array().unwrap()[1];
        assert!(!bus.has("effectsOn"));
        let slot0 = &bus.get("effects").unwrap().as_array().unwrap()[0];
        assert!(!slot0.has("title"));
        assert_eq!(slot0.get("on").and_then(Json::as_bool), Some(false));
    }

    // Derived from src/ProjectDowngrade.cpp's 0.1.27 step: the 0.1.28 additions are dropped or flattened, with one
    // loss line per kind that plays differently.
    #[test]
    fn to_release_0127_drops_the_0128_additions() {
        let clip = |groove: f64, envelope: f64| {
            Json::Array(vec![
                Json::Number(0.0),
                Json::Number(10.0),
                Json::Number(1.0),
                Json::Number(60.0),
                Json::Number(0.8),
                Json::Number(0.5),
                Json::Number(0.0),
                Json::Bool(false),
                Json::Bool(false),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.5),
                Json::Number(0.5),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(0.0),
                Json::Number(groove),
                Json::Number(envelope),
                Json::Bool(true),
            ])
        };
        let mut doc = Json::Object(vec![
            ("savedBy".into(), Json::String("0.1.30".into())),
            ("beatUnit".into(), Json::Number(8.0)),
            ("linkTracksToMixer".into(), Json::Bool(true)),
            ("midiGenerate".into(), Json::Object(vec![])),
            ("playlistRowHeight".into(), Json::Number(20.0)),
            ("beatsLaw190gx".into(), Json::Bool(true)),
            ("sfModBase190he".into(), Json::Bool(true)),
            ("clipEnvelopes".into(), Json::Bool(true)),
            (
                "playlist".into(),
                Json::Array(vec![clip(2.0, 0.0), clip(0.0, -1.0)]),
            ),
            (
                "channels".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("name".into(), Json::String("Kick".into())),
                        ("instrument".into(), Json::String("sampler".into())),
                        ("cutOthersOnly".into(), Json::Bool(true)),
                        ("cutAtNoteEnd".into(), Json::Bool(false)),
                        ("editorScale".into(), Json::Number(1.0)),
                        ("simplePad".into(), Json::Object(vec![])),
                        ("trackFreeze".into(), Json::Bool(true)),
                        (
                            "samplerSettings".into(),
                            Json::Object(vec![
                                ("warpModes".into(), Json::Number(1.0)),
                                ("stretchMethod".into(), Json::Number(3.0)),
                            ]),
                        ),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Font".into())),
                        ("instrument".into(), Json::String("soundfont".into())),
                    ]),
                ]),
            ),
            (
                "automations".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("name".into(), Json::String("Two targets".into())),
                        (
                            "links".into(),
                            Json::Array(vec![
                                Json::Array(vec![Json::String("x".into()), Json::Number(1.0)]),
                                Json::Array(vec![Json::String("y".into())]),
                            ]),
                        ),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Formula".into())),
                        (
                            "links".into(),
                            Json::Array(vec![Json::Array(vec![
                                Json::String("x".into()),
                                Json::Number(1.0),
                                Json::Number(2.0),
                                Json::Number(3.0),
                                Json::String("a*2".into()),
                            ])]),
                        ),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Plain".into())),
                        ("links".into(), Json::Array(vec![Json::Array(vec![Json::String("x".into())])])),
                    ]),
                ]),
            ),
            (
                "mixer".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Master".into())),
                    (
                        "effects".into(),
                        Json::Array(vec![Json::Object(vec![
                            ("kind".into(), Json::String("anvilBus".into())),
                            ("on".into(), Json::Bool(true)),
                            ("row".into(), Json::Number(0.0)),
                            ("params".into(), Json::Array(vec![])),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let mut lost = Vec::new();
        to_release_0127(&mut doc, &mut lost);

        let texts: Vec<&str> = lost.iter().map(|l| l.text).collect();
        assert_eq!(
            texts,
            vec![
                "Anvil Bus is not in this release: it becomes a switched-off Utility in its slot, and its automation does nothing ({0})",
                "Cut group modes (\"Cut others only\", \"Cut at the note's end\"): {0}",
                "Simple workflow pad settings (mode, tone, release, group): {0}",
                "Warp mode settings (Preserve, loop mode, grain sizes) go back to their defaults: {0}",
                "Freeze Track: these channels play live again (the same sound, more CPU): {0}",
                "Plugin window sizes (Scale)",
                "Beats warping uses this release's older (Classic) law: {0}",
                "Soundfont modulation knobs centre at this release's older value: {0}",
                "{0} audio clip envelope(s): those clips play at their own level and pan",
                "{0} Playlist clip groove(s): those clips play straight",
                "Automation clips with several targets or a formula drive only their first target, 1:1: {0}",
                "The time signature's beat unit: n/{0} becomes n/4",
                "\"Link Playlist tracks to mixer tracks\" (a setting)",
                "MIDI generator settings",
                "The Playlist's row height",
            ]
        );
        assert_eq!(lost[1].detail, "\"Kick\"");
        assert_eq!(lost[8].detail, "1"); // only the second clip has an envelope (index 25 >= 0)
        assert_eq!(lost[9].detail, "1"); // only the first clip has a groove
        assert_eq!(lost[10].detail, "\"Two targets\", \"Formula\"");
        assert_eq!(lost[11].detail, "8");
        assert!(lost[0].sound && lost[1].sound && !lost[4].sound && !lost[5].sound && !lost[12].sound);

        let root = doc;
        assert!(!root.has("beatUnit") && !root.has("linkTracksToMixer") && !root.has("midiGenerate"));
        assert!(!root.has("playlistRowHeight") && !root.has("beatsLaw190gx") && !root.has("sfModBase190he"));
        assert!(!root.has("clipEnvelopes"));
        assert_eq!(root.get("playlist").unwrap().as_array().unwrap()[0].as_array().unwrap().len(), 24);
        let channel = &root.get("channels").unwrap().as_array().unwrap()[0];
        assert!(!channel.has("cutOthersOnly") && !channel.has("cutAtNoteEnd") && !channel.has("editorScale"));
        assert!(!channel.has("simplePad") && !channel.has("trackFreeze"));
        assert!(!channel.get("samplerSettings").unwrap().has("warpModes"));
        let slot = &root.get("mixer").unwrap().as_array().unwrap()[0].get("effects").unwrap().as_array().unwrap()[0];
        assert_eq!(slot.get("kind").and_then(Json::as_str), Some("utility"));
        assert_eq!(slot.get("on").and_then(Json::as_bool), Some(false));
        assert_eq!(slot.get("row").and_then(Json::as_i64), Some(0));
        assert!(!slot.has("params"));
        assert!(root.get("automations").unwrap().as_array().unwrap().iter().all(|a| !a.has("links")));
    }

    // The rest of the 0.1.31 step: newer automation targets, Kilohearts laws, engineRev 5/6 behaviour and the
    // engine revision caps.
    #[test]
    fn to_release_0131_reports_the_newer_behaviour() {
        let params = |law: f64, value: f64| {
            let mut p = vec![Json::Number(0.0); 20];
            p[12] = Json::Number(law);
            p[13] = Json::Number(value);
            Json::Array(p)
        };
        let mut doc = Json::Object(vec![
            (
                "channels".into(),
                Json::Array(vec![
                    Json::Object(vec![("name".into(), Json::String("Osc".into())), ("instrument".into(), Json::String("threeosc".into())), ("engineRev".into(), Json::Number(4.0))]),
                    Json::Object(vec![("name".into(), Json::String("Ctl".into())), ("instrument".into(), Json::String("controller".into())), ("engineRev".into(), Json::Number(6.0))]),
                    Json::Object(vec![("name".into(), Json::String("Font".into())), ("instrument".into(), Json::String("soundfont".into())), ("engineRev".into(), Json::Number(5.0))]),
                    Json::Object(vec![("name".into(), Json::String("Bass".into())), ("instrument".into(), Json::String("boobass".into())), ("engineRev".into(), Json::Number(5.0))]),
                    Json::Object(vec![("name".into(), Json::String("Plain".into())), ("instrument".into(), Json::String("sampler".into())), ("engineRev".into(), Json::Number(8.0))]),
                ]),
            ),
            (
                "mixer".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Master".into())),
                    (
                        "effects".into(),
                        Json::Array(vec![
                            Json::Object(vec![("kind".into(), Json::String("effector".into())), ("params".into(), params(50.0 / 64.0, 0.0))]),
                            Json::Object(vec![("kind".into(), Json::String("effector".into())), ("params".into(), params(52.0 / 64.0, 0.0))]),
                            Json::Object(vec![("kind".into(), Json::String("effector".into())), ("params".into(), params(53.0 / 64.0, 0.5))]),
                            Json::Object(vec![
                                ("kind".into(), Json::String("peakController".into())),
                                ("engineRev".into(), Json::Number(3.0)),
                                ("params".into(), Json::Array(vec![])),
                            ]),
                        ]),
                    ),
                ])]),
            ),
            (
                "automations".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("name".into(), Json::String("Pitch clip".into())),
                        ("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(f64::from(CHANNEL_PITCH_PARAM))])),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Osc clip".into())),
                        ("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(1.0)])),
                    ]),
                    Json::Object(vec![("source".into(), Json::Array(vec![Json::Number(0.0), Json::Number(0.0), Json::Number(0.0), Json::Number(1.0)]))]),
                    Json::Object(vec![("source".into(), Json::Array(vec![Json::Number(0.0), Json::Number(3.0), Json::Number(0.0), Json::Number(-1.0)]))]),
                ]),
            ),
            (
                "patterns".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Pat".into())),
                    (
                        "events".into(),
                        Json::Array(vec![
                            Json::Object(vec![("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(f64::from(CHANNEL_PITCH_PARAM))]))]),
                            Json::Object(vec![("target".into(), Json::Array(vec![Json::String("channelParam".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(1.0)]))]),
                        ]),
                    ),
                    (
                        "notes".into(),
                        Json::Array(vec![
                            Json::Array(vec![Json::Number(0.0), Json::Number(100.0), Json::Number(2.0), Json::Number(60.0), Json::Number(0.5), Json::Number(0.0), Json::Number(0.0), Json::Bool(false), Json::Bool(true)]),
                            Json::Array(vec![Json::Number(0.0), Json::Number(100.0), Json::Number(3.0), Json::Number(60.0), Json::Number(0.5), Json::Number(0.0), Json::Number(0.0), Json::Bool(false), Json::Bool(true)]),
                        ]),
                    ),
                ])]),
            ),
        ]);
        let mut lost = Vec::new();
        to_release_0131(&mut doc, &mut lost);
        let texts: Vec<&str> = lost.iter().map(|l| l.text).collect();
        assert_eq!(texts.len(), 9, "{texts:?}");
        assert!(texts[0].starts_with("Automation of a channel's Pitch knob"));
        assert!(texts[1].starts_with("Automation of 3x Osc's parameters"));
        assert!(texts[2].starts_with("Effector's newer Kilohearts laws (the Comb Filter"));
        assert!(texts[3].starts_with("Effector's Kilohearts Flanger and Dual Delay laws"));
        assert!(texts[4].starts_with("Slide notes move only the pitch"));
        assert!(texts[5].starts_with("SoundFont channels play low velocities"));
        assert!(texts[6].starts_with("BooBass plays every note at full level"));
        assert!(texts[7].starts_with("Peak and Envelope Controller links"));
        assert!(texts[8].starts_with("Effector's newer Kilohearts laws (the kHs Ring Mod"));

        let mixer = doc.get("mixer").unwrap().as_array().unwrap();
        let fx = mixer[0].get("effects").unwrap().as_array().unwrap();
        assert_eq!(fx[0].get("params").unwrap().as_array().unwrap().len(), 12);
        assert_eq!(fx[1].get("params").unwrap().as_array().unwrap().len(), 12);
        let ring = fx[2].get("params").unwrap().as_array().unwrap();
        assert_eq!(ring[12], Json::Number(0.125));
        assert!(ring[13].as_f64().unwrap() > 0.5);
        assert_eq!(fx[3].get("engineRev").and_then(Json::as_i64), Some(2));
        for c in doc.get("channels").unwrap().as_array().unwrap() {
            assert_eq!(c.get("engineRev").and_then(Json::as_i64), Some(3));
        }
    }

    // Round 190nu: the Piano roll's key markers keep their names, not their keys.
    #[test]
    fn key_markers_for_0130_drops_the_keys() {
        let mut doc = Json::Object(vec![(
            "patterns".into(),
            Json::Array(vec![Json::Object(vec![
                ("name".into(), Json::String("Pat".into())),
                ("markerKeys".into(), Json::Array(vec![Json::Number(0.0), Json::Number(3.0)])),
            ])]),
        )]);
        let mut lost = Vec::new();
        key_markers_for_0130(&mut doc, &mut lost);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "2");
        assert!(!lost[0].sound);
        assert!(!doc.get("patterns").unwrap().as_array().unwrap()[0].has("markerKeys"));
    }

    // Round 190pj (issue #241): a JSFX slot becomes empty; a channel becomes an empty Sampler.
    #[test]
    fn jsfx_for_0130_empties_jsfx_slots_and_channels() {
        let plugin = |id: &str| Json::Object(vec![("id".into(), Json::String(id.into()))]);
        let mut doc = Json::Object(vec![
            (
                "mixer".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Master".into())),
                    (
                        "effects".into(),
                        Json::Array(vec![
                            Json::Object(vec![
                                ("kind".into(), Json::String("plugin".into())),
                                ("plugin".into(), plugin("JSFX-1")),
                                ("engineRev".into(), Json::Number(1.0)),
                                ("params".into(), Json::Array(vec![Json::Number(1.0)])),
                            ]),
                            Json::Object(vec![
                                ("kind".into(), Json::String("plugin".into())),
                                ("plugin".into(), plugin("VST-2")),
                                ("params".into(), Json::Array(vec![])),
                            ]),
                        ]),
                    ),
                ])]),
            ),
            (
                "channels".into(),
                Json::Array(vec![
                    Json::Object(vec![
                        ("name".into(), Json::String("Gen".into())),
                        ("instrument".into(), Json::String("plugin".into())),
                        ("plugin".into(), plugin("JSFX-2")),
                        ("pluginState".into(), Json::String("state".into())),
                        ("samplePath".into(), Json::String("sample.wav".into())),
                        (
                            "patcher".into(),
                            Json::Object(vec![(
                                "nodes".into(),
                                Json::Array(vec![Json::Object(vec![(
                                    "effect".into(),
                                    Json::Object(vec![
                                        ("kind".into(), Json::String("plugin".into())),
                                        ("plugin".into(), plugin("JSFX-3")),
                                        ("params".into(), Json::Array(vec![])),
                                    ]),
                                )])]),
                            )]),
                        ),
                    ]),
                    Json::Object(vec![
                        ("name".into(), Json::String("Keep".into())),
                        ("instrument".into(), Json::String("plugin".into())),
                        ("plugin".into(), plugin("VST-3")),
                    ]),
                ]),
            ),
            (
                "automations".into(),
                Json::Array(vec![Json::Object(vec![(
                    "target".into(),
                    Json::Array(vec![Json::String("effectParam".into()), Json::Number(0.0), Json::Number(0.0), Json::Number(1.0)]),
                )])]),
            ),
        ]);
        let mut lost = Vec::new();
        jsfx_for_0130(&mut doc, &mut lost);
        assert_eq!(lost.len(), 1);
        assert!(lost[0].sound);
        assert_eq!(lost[0].detail, "#0 \"Master\" \u{203a} 1, Patcher, \"Gen\"");
        let fx = doc.get("mixer").unwrap().as_array().unwrap()[0].get("effects").unwrap().as_array().unwrap();
        assert_eq!(fx[0].get("kind").and_then(Json::as_str), Some("utility"));
        assert_eq!(fx[0].get("on").and_then(Json::as_bool), Some(false));
        assert!(!fx[0].has("plugin") && !fx[0].has("engineRev"));
        assert_eq!(fx[0].get("params").unwrap().as_array().unwrap().len(), 0);
        assert_eq!(fx[1].get("kind").and_then(Json::as_str), Some("plugin"));
        let channels = doc.get("channels").unwrap().as_array().unwrap();
        assert_eq!(channels[0].get("instrument").and_then(Json::as_str), Some("sampler"));
        assert!(!channels[0].has("plugin") && !channels[0].has("pluginState") && !channels[0].has("samplePath"));
        assert_eq!(channels[1].get("instrument").and_then(Json::as_str), Some("plugin"));
        let nested = &channels[0].get("patcher").unwrap().get("nodes").unwrap().as_array().unwrap()[0]
            .get("effect")
            .unwrap();
        assert_eq!(nested.get("kind").and_then(Json::as_str), Some("utility"));
        assert_eq!(
            doc.get("automations").unwrap().as_array().unwrap()[0].get("target").unwrap().as_array().unwrap()[0].as_str(),
            Some("none")
        );
    }

    // Round 190pm: ratchets become their strikes as notes, a Condition is dropped, FL's repeat wins.
    #[test]
    fn note_repeats_for_0131_splits_ratchets() {
        let note = |start: f64, length: f64, ratchets: f64, bend: f64, condition: f64, cycle: f64, repeat: f64, fields: usize| {
            let mut f = vec![Json::Number(0.0); fields];
            f[0] = Json::Number(start);
            f[1] = Json::Number(length);
            f[2] = Json::Number(1.0);
            f[3] = Json::Number(60.0);
            f[4] = Json::Number(0.5);
            if fields > 20 {
                f[20] = Json::Number(repeat);
            }
            if fields > 21 {
                f[21] = Json::Number(ratchets);
                f[22] = Json::Number(bend);
                f[23] = Json::Number(condition);
                f[24] = Json::Number(cycle);
            }
            Json::Array(f)
        };
        let pattern = Json::Object(vec![
            ("name".into(), Json::String("Pat".into())),
            (
                "notes".into(),
                Json::Array(vec![
                    note(0.0, 100.0, 4.0, 0.5, 0.0, 0.0, 0.0, 25), // split into four
                    note(10.0, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5),  // short: untouched
                    note(20.0, 100.0, 4.0, 0.0, 1.0, 2.0, 1.0, 25), // FL repeat set: kept (truncated), Condition counted
                    note(30.0, 3.0, 8.0, 0.0, 0.0, 0.0, 0.0, 25), // shorter than the ratchets: kept
                ]),
            ),
        ]);
        let mut doc = Json::Object(vec![("patterns".into(), Json::Array(vec![pattern]))]);
        let mut lost = Vec::new();
        note_repeats_for_0131(&mut doc, &mut lost);
        assert_eq!(lost.len(), 2);
        assert_eq!(lost[0].detail, "1");
        assert!(!lost[0].sound);
        assert_eq!(lost[1].detail, "1");
        assert!(lost[1].sound);

        let notes = doc.get("patterns").unwrap().as_array().unwrap()[0].get("notes").unwrap().as_array().unwrap();
        // the four strikes of the first note, sorted with the other notes by start
        assert_eq!(notes.len(), 7);
        let starts: Vec<i64> = notes.iter().map(|n| n.as_array().unwrap()[0].as_i64().unwrap()).collect();
        assert_eq!(starts, vec![0, 10, 20, 25, 30, 50, 75]);
        let strikes: Vec<&Json> = notes.iter().filter(|n| n.as_array().unwrap().len() == 21 && n.as_array().unwrap()[1].as_i64() == Some(25)).collect();
        assert_eq!(strikes.len(), 4);
        let velocities: Vec<f64> = strikes.iter().map(|n| n.as_array().unwrap()[4].as_f64().unwrap()).collect();
        assert_eq!(velocities, vec![0.5, 0.583, 0.667, 0.75]);
        // every note lost the ratchet / Condition fields
        assert!(notes.iter().all(|n| n.as_array().unwrap().len() <= 21));
    }

    // PR #260: 0.1.31 holds 10 effect slots per insert; slots past 10 are left out and their automation detached.
    #[test]
    fn slots_for_0131_keeps_ten_and_detaches_the_rest() {
        let effects: Vec<Json> = (0..12)
            .map(|i| {
                Json::Object(vec![
                    ("kind".into(), Json::String("utility".into())),
                    ("params".into(), Json::Array(vec![Json::Number(i as f64)])),
                ])
            })
            .collect();
        let mut doc = Json::Object(vec![
            (
                "mixer".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("Master".into())),
                    ("slotRows".into(), Json::Number(25.0)),
                    ("effects".into(), Json::Array(effects)),
                ])]),
            ),
            (
                "automations".into(),
                Json::Array(vec![
                    Json::Object(vec![("target".into(), Json::Array(vec![
                        Json::String("effectParam".into()),
                        Json::Number(0.0),
                        Json::Number(10.0),
                        Json::Number(2.0),
                    ]))]),
                    Json::Object(vec![("target".into(), Json::Array(vec![
                        Json::String("effectMix".into()),
                        Json::Number(0.0),
                        Json::Number(11.0),
                        Json::Number(0.0),
                    ]))]),
                    Json::Object(vec![("target".into(), Json::Array(vec![
                        Json::String("effectMix".into()),
                        Json::Number(0.0),
                        Json::Number(9.0),
                        Json::Number(0.0),
                    ]))]),
                ]),
            ),
        ]);
        let mut lost = Vec::new();
        slots_for_0131(&mut doc, &mut lost);
        assert_eq!(lost.len(), 1);
        assert!(lost[0].sound);
        assert_eq!(lost[0].detail, "#0 \"Master\" \u{203a} 11, #0 \"Master\" \u{203a} 12");
        let track = &doc.get("mixer").unwrap().as_array().unwrap()[0];
        assert!(!track.has("slotRows"));
        assert_eq!(track.get("effects").unwrap().as_array().unwrap().len(), 10);
        let autos = doc.get("automations").unwrap().as_array().unwrap();
        assert_eq!(autos[0].get("target").unwrap().as_array().unwrap()[0].as_str(), Some("none"));
        assert_eq!(autos[1].get("target").unwrap().as_array().unwrap()[0].as_str(), Some("none"));
        assert_eq!(autos[2].get("target").unwrap().as_array().unwrap()[0].as_str(), Some("effectMix"));
    }

    // The keys go even when nothing is lost, so no line is written for an empty project.
    #[test]
    fn to_release_0127_quiet_when_nothing_plays() {
        let mut doc = Json::Object(vec![
            ("beatsLaw190gx".into(), Json::Bool(true)),
            ("clipEnvelopes".into(), Json::Bool(true)),
            (
                "channels".into(),
                Json::Array(vec![Json::Object(vec![
                    ("instrument".into(), Json::String("sampler".into())),
                    ("samplerSettings".into(), Json::Object(vec![("stretchMethod".into(), Json::Number(0.0))])),
                ])]),
            ),
            ("playlist".into(), Json::Array(vec![Json::Array(vec![Json::Number(1.0)])])),
            (
                "automations".into(),
                Json::Array(vec![Json::Object(vec![
                    ("name".into(), Json::String("One".into())),
                    ("links".into(), Json::Array(vec![Json::Array(vec![Json::String("x".into())])])),
                ])]),
            ),
        ]);
        let mut lost = Vec::new();
        to_release_0127(&mut doc, &mut lost);
        assert!(lost.is_empty());
        assert!(!doc.has("beatsLaw190gx") && !doc.has("clipEnvelopes"));
        assert!(!doc.get("automations").unwrap().as_array().unwrap()[0].has("links"));
    }

    // --- The full chain: 0.1.30, 0.1.28 and for_release ---------------------

    fn parse(text: &str) -> Json {
        Json::parse(text).unwrap()
    }

    // Derived from ProjectDowngrade.cpp's toRelease0130 comment (round 190ni): LYNX Model is not
    // in 0.1.30, so its channel becomes an empty Sampler and the line names it.
    #[test]
    fn to_release_0130_turns_lynx_model_into_an_empty_sampler() {
        let mut root = parse(
            r#"{"channels":[{"name":"Model","instrument":"lynxmodel","modelParams":"1 2","pluginState":"PS","samplePath":"s"}]}"#,
        );
        let mut lost = Vec::new();
        chain::to_release_0130(&mut root, &mut lost);
        let channel = &root.get("channels").unwrap().as_array().unwrap()[0];
        assert_eq!(channel.get("instrument").and_then(Json::as_str), Some("sampler"));
        assert!(!channel.has("modelParams") && !channel.has("pluginState") && !channel.has("samplePath"));
        assert_eq!(lost.len(), 1);
        assert!(lost[0].text.starts_with("LYNX Model is not in this release"));
        assert!(lost[0].sound);
        assert!(lost[0].detail.contains("Model"));
    }

    // Derived from the 0.1.30 Sections step (round 190ol, P1): each section becomes a plain
    // Playlist marker at its start, named after it, and the lane goes.
    #[test]
    fn to_release_0130_turns_sections_into_markers() {
        let mut root = parse(
            r#"{"arrangements":[{"sections":[[96,0,"Chorus"],[0,0,"Intro"]],"markers":[[0,"Intro",0,4]]}]}"#,
        );
        let mut lost = Vec::new();
        chain::to_release_0130(&mut root, &mut lost);
        let arrangement = &root.get("arrangements").unwrap().as_array().unwrap()[0];
        assert!(!arrangement.has("sections"));
        let markers = arrangement.get("markers").unwrap().as_array().unwrap();
        // the existing marker is not doubled; the new one is inserted in tick order
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].as_array().unwrap()[1].as_str(), Some("Intro"));
        assert_eq!(markers[1].as_array().unwrap()[1].as_str(), Some("Chorus"));
        assert_eq!(markers[1].as_array().unwrap()[0].as_i64(), Some(96));
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].detail, "2");
        assert!(lost[0].text.contains("song section"));
        assert!(!lost[0].sound);
    }

    // Derived from ProjectDowngrade.cpp's toRelease0128 comments: PDC level automation, tempo
    // markers, and the 0.1.30 rollup (Tetra becomes an empty Sampler).
    #[test]
    fn to_release_0128_reports_pdc_tempo_markers_and_converts_tetra() {
        let mut root = parse(
            r#"{
                "mixerLevelPdc190hq": true,
                "automations": [
                    {"name": "Volume", "target": ["mixerVolume", 0, 0, 0], "tempoMarkers": true,
                     "points": [[0, 1], [4, 2], [8, 3]]},
                    {"name": "Plain", "target": ["channelParam", 0, 0, 0]}
                ],
                "channels": [{"name": "Bass", "instrument": "tetra", "modelParams": "1", "pluginState": "x"}]
            }"#,
        );
        let mut lost = Vec::new();
        chain::to_release_0128(&mut root, &mut lost);
        assert!(!root.has("mixerLevelPdc190hq"));
        let automations = root.get("automations").unwrap().as_array().unwrap();
        assert!(!automations[0].has("tempoMarkers"));
        let channel = &root.get("channels").unwrap().as_array().unwrap()[0];
        assert_eq!(channel.get("instrument").and_then(Json::as_str), Some("sampler"));
        assert!(!channel.has("modelParams") && !channel.has("pluginState"));
        assert!(lost.iter().any(|l| l.text.contains("Compensate fader") && l.sound));
        assert!(lost.iter().any(|l| l.text.contains("tempo marker") && l.detail == "2" && !l.sound));
        assert!(lost.iter().any(|l| l.text.starts_with("Tetra") && l.sound));
    }

    // forRelease runs the steps newest first and stops at the chosen release.
    #[test]
    fn for_release_runs_every_step_up_to_the_release() {
        let project = r#"{
            "savedBy": "0.1.34",
            "beatUnit": 8,
            "exportMarkers": true,
            "mixerLevelPdc190hq": true,
            "arrangements": [{"markers": [[0, "Intro", 4, 4, 2]]}],
            "automations": [{"name": "Volume", "target": ["mixerVolume", 0, 0, 0]}],
            "channels": [
                {"name": "Model", "instrument": "lynxmodel"},
                {"name": "Bass", "instrument": "tetra"}
            ]
        }"#;
        let c = for_release(project, "0.1.30");
        assert!(c.ok, "{}", c.error);
        let root = parse(&c.json);
        assert_eq!(root.get("savedBy").and_then(Json::as_str), Some("0.1.30"));
        assert_eq!(root.get("copiedFrom").and_then(Json::as_str), Some("0.1.34"));
        assert!(root.has("beatUnit"), "0.1.27's step must not run for 0.1.30");
        let channels = root.get("channels").unwrap().as_array().unwrap();
        assert_eq!(channels[0].get("instrument").and_then(Json::as_str), Some("sampler"));
        assert_eq!(channels[1].get("instrument").and_then(Json::as_str), Some("tetra"));

        let c = for_release(project, "0.1.27");
        assert!(c.ok, "{}", c.error);
        let root = parse(&c.json);
        assert_eq!(root.get("savedBy").and_then(Json::as_str), Some("0.1.27"));
        assert!(!root.has("beatUnit") && !root.has("exportMarkers") && !root.has("mixerLevelPdc190hq"));
        let channels = root.get("channels").unwrap().as_array().unwrap();
        assert_eq!(channels[1].get("instrument").and_then(Json::as_str), Some("sampler"));
        assert!(c.lost.iter().any(|l| l.text.starts_with("Tetra")));
        assert!(c.lost.iter().any(|l| l.text.contains("beat unit")));
    }

    #[test]
    fn for_release_rejects_unknown_release_and_bad_json() {
        assert!(for_release("{}", "0.0.1").error.contains("no such release"));
        assert_eq!(for_release("{", "0.1.27").error, "not a project");
        assert_eq!(for_release("[]", "0.1.27").error, "not a project");
        assert_eq!(releases(), RELEASES.to_vec());
    }

    // round 190pe (P20): each track keeps the version it plays.
    #[test]
    fn for_release_keeps_the_active_track_version() {
        let project = r#"{
            "savedBy": "0.1.34",
            "playlistTrackVersions": [
                {"track": 0, "active": 1, "arrangement": 2, "versions": [{"name": "A"}, {"name": "B"}, {"name": "C"}]}
            ]
        }"#;
        let c = for_release(project, "0.1.27");
        assert!(c.ok, "{}", c.error);
        let root = parse(&c.json);
        let row = &root.get("playlistTrackVersions").unwrap().as_array().unwrap()[0];
        let versions = row.get("versions").unwrap().as_array().unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].get("name").and_then(Json::as_str), Some("B"));
        assert_eq!(row.get("active").and_then(Json::as_i64), Some(0));
        assert_eq!(row.get("arrangement").and_then(Json::as_i64), Some(0));
        assert!(c.lost.iter().any(|l| l.text.contains("track version") && l.detail == "2"));
    }

    // round 190pe (P20): the curves only the dropped versions' lanes used go with them
    // (`trackversions::keepActiveOnly` / `Song::remove_automation`), and the later indices follow.
    #[test]
    fn for_release_removes_the_curves_only_dropped_versions_used() {
        let project = r#"{
            "savedBy": "0.1.34",
            "automations": [
                {"name": "dropped0"},
                {"name": "keptLane"},
                {"name": "dropped2"},
                {"name": "clipUsed"}
            ],
            "playlistTracks": [
                {"lanes": [[1, 0]]}
            ],
            "playlistTrackVersions": [
                {"track": 0, "active": 1, "arrangement": 0, "versions": [
                    {"name": "A", "lanes": [[0, 0]]},
                    {"name": "B"},
                    {"name": "C", "lanes": [[2, 0]]}
                ]}
            ],
            "playlist": [[0, 0, 0, 960, 0, 2, 3]]
        }"#;
        let c = for_release(project, "0.1.27");
        assert!(c.ok, "{}", c.error);
        let root = parse(&c.json);
        let names: Vec<&str> = root
            .get("automations")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a.get("name"))
            .filter_map(Json::as_str)
            .collect();
        assert_eq!(names, ["keptLane", "clipUsed"]);
        let lane = &root.get("playlistTracks").unwrap().as_array().unwrap()[0]
            .get("lanes")
            .unwrap()
            .as_array()
            .unwrap()[0];
        assert_eq!(lane.as_array().unwrap()[0].as_i64(), Some(0));
        let clip = &root.get("playlist").unwrap().as_array().unwrap()[0];
        assert_eq!(clip.as_array().unwrap()[6].as_i64(), Some(1));
        let versions = root.get("playlistTrackVersions").unwrap().as_array().unwrap()[0]
            .get("versions")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].get("name").and_then(Json::as_str), Some("B"));
    }

}

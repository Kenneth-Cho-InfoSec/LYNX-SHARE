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
}

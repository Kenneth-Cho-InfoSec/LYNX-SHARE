//! Port of src/core/BlxImport.cpp: a BandLab project (`.blx`, JSON) into the model boundary.
//!
//! The file's revision JSON is read (a small JSON reader, as the C++ has its own), tracks and regions become
//! channels, clips and patterns, and the effects / automation are kept. Sample files are looked up in the
//! `files` map the caller supplies (the boundary has no file system); a region whose file is missing is
//! counted in the report.

use crate::flp_import::{kind_name, FlpImportReport};
use crate::model::{
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, EffectInfo, InstrumentInfo, MemoryProject,
    MixerInsertInfo, NoteInfo, ParamValue, Params, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo, TrackKind,
    ZoneInfo,
};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// JSON

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }
    pub fn str_field(&self, key: &str) -> String {
        match self.get(key) {
            Some(Json::Str(s)) => s.clone(),
            _ => String::new(),
        }
    }
    pub fn num_field(&self, key: &str, fallback: f64) -> f64 {
        match self.get(key) {
            Some(Json::Num(n)) => *n,
            Some(Json::Bool(b)) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            _ => fallback,
        }
    }
    pub fn flag(&self, key: &str) -> bool {
        match self.get(key) {
            Some(Json::Bool(b)) => *b,
            Some(Json::Num(n)) => *n != 0.0,
            _ => false,
        }
    }
    pub fn list(&self, key: &str) -> Vec<&Json> {
        match self.get(key) {
            Some(Json::Arr(items)) => items.iter().collect(),
            _ => Vec::new(),
        }
    }
}

struct JsonReader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonReader<'a> {
    fn new(b: &'a [u8]) -> Self {
        let mut i = 0;
        if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
            i = 3;
        }
        Self { b, i }
    }
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn parse(&mut self) -> Result<Json, String> {
        self.ws();
        if self.i >= self.b.len() {
            return Err("unexpected end".into());
        }
        match self.b[self.i] {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string().map(Json::Str),
            b't' if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Json::Bool(true))
            }
            b'f' if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Json::Bool(false))
            }
            b'n' if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Json::Null)
            }
            _ => self.number(),
        }
    }
    fn object(&mut self) -> Result<Json, String> {
        self.i += 1;
        let mut map = BTreeMap::new();
        loop {
            self.ws();
            if self.i < self.b.len() && self.b[self.i] == b'}' {
                self.i += 1;
                return Ok(Json::Obj(map));
            }
            let key = self.string()?;
            self.ws();
            if self.i >= self.b.len() || self.b[self.i] != b':' {
                return Err("expected ':'".into());
            }
            self.i += 1;
            let value = self.parse()?;
            map.insert(key, value);
            self.ws();
            if self.i < self.b.len() && self.b[self.i] == b',' {
                self.i += 1;
            } else if self.i < self.b.len() && self.b[self.i] == b'}' {
                self.i += 1;
                return Ok(Json::Obj(map));
            } else {
                return Err("expected ',' or '}'".into());
            }
        }
    }
    fn array(&mut self) -> Result<Json, String> {
        self.i += 1;
        let mut items = Vec::new();
        loop {
            self.ws();
            if self.i < self.b.len() && self.b[self.i] == b']' {
                self.i += 1;
                return Ok(Json::Arr(items));
            }
            items.push(self.parse()?);
            self.ws();
            if self.i < self.b.len() && self.b[self.i] == b',' {
                self.i += 1;
            } else if self.i < self.b.len() && self.b[self.i] == b']' {
                self.i += 1;
                return Ok(Json::Arr(items));
            } else {
                return Err("expected ',' or ']'".into());
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.ws();
        if self.i >= self.b.len() || self.b[self.i] != b'"' {
            return Err("expected string".into());
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    if self.i >= self.b.len() {
                        break;
                    }
                    let e = self.b[self.i];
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
                            let hex = self.b.get(self.i..self.i + 4).ok_or("bad \\u escape")?;
                            let text = std::str::from_utf8(hex).map_err(|_| "bad \\u escape")?;
                            let code = u32::from_str_radix(text, 16).map_err(|_| "bad \\u escape")?;
                            self.i += 4;
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => out.push(e as char),
                    }
                }
                _ => {
                    // UTF-8: copy the whole character
                    let start = self.i - 1;
                    let len = if c < 0x80 { 1 } else if c >> 5 == 0b110 { 2 } else if c >> 4 == 0b1110 { 3 } else { 4 };
                    let end = (start + len).min(self.b.len());
                    if let Ok(s) = std::str::from_utf8(&self.b[start..end]) {
                        out.push_str(s);
                    }
                    self.i = end;
                }
            }
        }
        Err("unterminated string".into())
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(self.b[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        {
            self.i += 1;
        }
        if start == self.i {
            return Err("unexpected character".into());
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number")?;
        text.parse::<f64>().map(Json::Num).map_err(|_| "bad number".into())
    }
}

pub fn parse_json(bytes: &[u8]) -> Result<Json, String> {
    JsonReader::new(bytes).parse()
}

// ---------------------------------------------------------------------------
// the BandLab project model

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub id: String,
    pub name: String,
    pub file: String,
    pub midi: bool,
    pub duration: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Region {
    pub id: String,
    pub name: String,
    pub sample_id: String,
    pub start: f64,
    pub end: f64,
    pub offset: f64,
    pub loop_length: f64,
    pub playback_rate: f64,
    pub pitch_shift: f64,
    pub gain: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

#[derive(Clone, Debug, Default)]
pub struct AutoPoint {
    pub beat: f64,
    pub value: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Effect {
    pub slug: String,
    pub bypass: bool,
    pub params: BTreeMap<String, f64>,
    pub text: BTreeMap<String, String>,
    pub automated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub r#type: String,
    pub soundbank: String,
    pub preset: String,
    pub color_name: String,
    pub order: i32,
    pub volume: f64,
    pub pan: f64,
    pub muted: bool,
    pub solo: bool,
    pub frozen: bool,
    pub regions: Vec<Region>,
    pub effects: Vec<Effect>,
    pub volume_automation: Vec<AutoPoint>,
    pub pan_automation: Vec<AutoPoint>,
    pub reverb_send: f64,
    pub has_patterns: bool,
    pub has_sampler_kit: bool,
    pub has_effect_automation: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub title: String,
    pub key: String,
    pub bpm: f64,
    pub numerator: i32,
    pub denominator: i32,
    pub master_volume: f64,
    pub mastering: String,
    pub tracks: Vec<Track>,
    pub samples: Vec<Sample>,
    pub aux_channels: i32,
    pub has_lyrics: bool,
}

fn find_revision(root: &Json) -> Option<&Json> {
    let mut level: Vec<&Json> = vec![root];
    for _ in 0..5 {
        if level.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for j in level {
            if let Some(Json::Arr(_)) = j.get("tracks") {
                return Some(j);
            }
            match j {
                Json::Obj(fields) => next.extend(fields.values()),
                // the C++ walks arrays too: { "revision": [ { ... } ] }
                Json::Arr(items) => next.extend(items),
                _ => {}
            }
        }
        level = next;
    }
    None
}

fn points(list: Option<&Json>) -> Vec<AutoPoint> {
    let Some(Json::Arr(items)) = list else { return Vec::new() };
    let mut out: Vec<AutoPoint> = items
        .iter()
        .filter(|p| p.get("position").is_some())
        .map(|p| AutoPoint { beat: p.num_field("position", 0.0).max(0.0), value: p.num_field("value", 0.0) })
        .collect();
    out.sort_by(|a, b| a.beat.partial_cmp(&b.beat).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn ext_of(path: &str) -> String {
    path.rsplit('.').next().unwrap_or("").to_lowercase()
}
fn stem_of(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match file.rfind('.') {
        Some(i) if i > 0 => file[..i].to_lowercase(),
        _ => file.to_lowercase(),
    }
}
fn midi_ext(e: &str) -> bool {
    e == "mid" || e == "midi"
}
fn audio_ext(e: &str) -> bool {
    matches!(e, "wav" | "flac" | "mp3" | "m4a" | "ogg" | "aif" | "aiff")
}

/// Reads a BandLab revision from a `.blx`'s bytes.
pub fn parse_project(bytes: &[u8]) -> Result<Project, String> {
    if bytes.len() >= 2 && bytes[0] == b'P' && bytes[1] == b'K' {
        return Err("a zipped BandLab project (unpack it first)".into());
    }
    let root = parse_json(bytes).map_err(|why| format!("not a BandLab project: {why}"))?;
    let rev = find_revision(&root).ok_or_else(|| "not a BandLab project: no tracks in the file".to_string())?;

    let mut p = Project { bpm: 120.0, numerator: 4, denominator: 4, master_volume: 1.0, ..Default::default() };
    if let Some(song) = rev.get("song") {
        p.title = song.str_field("name");
    }
    if p.title.is_empty() {
        p.title = rev.str_field("title");
    }
    p.key = rev.str_field("key");
    p.master_volume = rev.num_field("volume", 1.0);
    if let Some(metro) = rev.get("metronome") {
        p.bpm = metro.num_field("bpm", 120.0);
        if let Some(sig) = metro.get("signature") {
            p.numerator = sig.num_field("notesCount", 4.0).round() as i32;
            p.denominator = sig.num_field("noteValue", 4.0).round() as i32;
        }
    }
    if let Some(m) = rev.get("mastering") {
        if matches!(m, Json::Obj(_)) && !m.flag("bypass") {
            p.mastering = m.str_field("preset");
        }
    }
    p.aux_channels = rev.list("auxChannels").len() as i32;
    if let Some(Json::Str(s)) = rev.get("lyrics") {
        p.has_lyrics = !s.is_empty();
    }

    for s in rev.list("samples") {
        let sample = Sample {
            id: s.str_field("id"),
            name: s.str_field("name"),
            file: s.str_field("file"),
            midi: s.flag("isMidi") || midi_ext(&ext_of(&s.str_field("file"))),
            duration: s.num_field("duration", 0.0).max(0.0),
        };
        if !sample.id.is_empty() {
            p.samples.push(sample);
        }
    }

    let mut order = 0;
    for t in rev.list("tracks") {
        if !matches!(t, Json::Obj(_)) {
            continue;
        }
        let mut track = Track {
            id: t.str_field("id"),
            name: t.str_field("name"),
            r#type: t.str_field("type"),
            soundbank: t.str_field("soundbank"),
            preset: t.str_field("preset"),
            color_name: t.str_field("colorName"),
            order: t.num_field("order", order as f64).round() as i32,
            volume: t.num_field("volume", 1.0).max(0.0),
            pan: t.num_field("pan", 0.0).clamp(-1.0, 1.0),
            muted: t.flag("isMuted"),
            solo: t.flag("isSolo"),
            frozen: t.flag("isFrozen"),
            has_patterns: !t.list("patterns").is_empty(),
            ..Default::default()
        };
        order += 1;
        if let Some(kit) = t.get("samplerKit") {
            track.has_sampler_kit = !matches!(kit, Json::Null);
        }
        if let Some(a) = t.get("automation") {
            track.volume_automation = points(a.get("volume"));
            track.pan_automation = points(a.get("pan"));
        }
        for send in t.list("auxSends") {
            track.reverb_send = track
                .reverb_send
                .max(send.num_field("sendLevel", send.num_field("SendLevel", 0.0)).clamp(0.0, 1.0));
        }
        for e in t.list("effects") {
            let mut fx = Effect { slug: e.str_field("slug"), bypass: e.flag("bypass"), ..Default::default() };
            if let Some(Json::Obj(params)) = e.get("params") {
                for (k, v) in params {
                    match v {
                        Json::Num(n) => {
                            fx.params.insert(k.clone(), *n);
                        }
                        Json::Bool(b) => {
                            fx.params.insert(k.clone(), if *b { 1.0 } else { 0.0 });
                        }
                        Json::Str(s) => {
                            fx.text.insert(k.clone(), s.clone());
                        }
                        _ => {}
                    }
                }
            }
            if let Some(Json::Obj(autos)) = e.get("automation") {
                fx.automated = autos.values().any(|v| matches!(v, Json::Arr(a) if !a.is_empty()));
            }
            track.has_effect_automation |= fx.automated;
            if !fx.slug.is_empty() {
                track.effects.push(fx);
            }
        }
        for r in t.list("regions") {
            let region = Region {
                id: r.str_field("id"),
                name: r.str_field("name"),
                sample_id: r.str_field("sampleId"),
                start: r.num_field("startPosition", 0.0).max(0.0),
                end: r.num_field("endPosition", r.num_field("startPosition", 0.0)),
                offset: r.num_field("sampleOffset", 0.0).max(0.0),
                loop_length: r.num_field("loopLength", 0.0).max(0.0),
                playback_rate: {
                    let v = r.num_field("playbackRate", 1.0);
                    if v > 0.01 && v < 100.0 {
                        v
                    } else {
                        1.0
                    }
                },
                pitch_shift: r.num_field("pitchShift", 0.0).clamp(-48.0, 48.0),
                gain: r.num_field("gain", 1.0).clamp(0.0, 4.0),
                fade_in: r.num_field("fadeIn", 0.0).max(0.0),
                fade_out: r.num_field("fadeOut", 0.0).max(0.0),
            };
            if region.end > region.start {
                track.regions.push(region);
            }
        }
        track.regions.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        p.tracks.push(track);
    }
    p.tracks.sort_by_key(|t| t.order);
    if !(10.0..=522.0).contains(&p.bpm) {
        p.bpm = 120.0;
    }
    Ok(p)
}

// ---------------------------------------------------------------------------
// MIDI

#[derive(Clone, Copy, Debug, Default)]
pub struct MidiNote {
    pub beat: f64,
    pub length: f64,
    pub key: i32,
    pub velocity: i32,
}

/// A Standard MIDI File's notes in quarter notes (format 0 or 1, every track and channel merged).
pub fn read_midi(b: &[u8]) -> Option<Vec<MidiNote>> {
    let n = b.len();
    let be32 = |at: usize| -> u32 {
        if at + 4 > n {
            return 0;
        }
        ((b[at] as u32) << 24) | ((b[at + 1] as u32) << 16) | ((b[at + 2] as u32) << 8) | b[at + 3] as u32
    };
    let mut at = 0usize;
    if n >= 20 && b.starts_with(b"RIFF") {
        for i in 12..n.saturating_sub(3).min(64) {
            if &b[i..i + 4] == b"MThd" {
                at = i;
                break;
            }
        }
    }
    if n < at + 14 || &b[at..at + 4] != b"MThd" {
        return None;
    }
    let header_length = be32(at + 4) as usize;
    let tracks = ((b[at + 10] as usize) << 8) | b[at + 11] as usize;
    let division = ((b[at + 12] as usize) << 8) | b[at + 13] as usize;
    if division == 0 || division & 0x8000 != 0 {
        return None;
    }
    at += 8 + header_length;

    let mut notes = Vec::new();
    for _ in 0..tracks {
        if at + 8 > n || &b[at..at + 4] != b"MTrk" {
            break;
        }
        let length = be32(at + 4) as usize;
        let mut p = at + 8;
        let stop = n.min(p + length);
        at = p + length;
        let mut tick: u64 = 0;
        let mut running = 0u8;
        let mut open: BTreeMap<i32, (u64, i32)> = BTreeMap::new();
        let var_len = |b: &[u8], p: &mut usize, stop: usize| -> u32 {
            let mut v = 0u32;
            for _ in 0..4 {
                if *p >= stop {
                    break;
                }
                let c = b[*p];
                *p += 1;
                v = (v << 7) | (c & 0x7F) as u32;
                if c & 0x80 == 0 {
                    break;
                }
            }
            v
        };
        while p < stop {
            tick += var_len(b, &mut p, stop) as u64;
            if p >= stop {
                break;
            }
            let mut status = b[p];
            if status & 0x80 != 0 {
                p += 1;
            } else {
                status = running;
            }
            if status == 0xFF {
                if p >= stop {
                    break;
                }
                p += 1;
                let len = var_len(b, &mut p, stop) as usize;
                p = (p + len).min(stop);
                continue;
            }
            if status == 0xF0 || status == 0xF7 {
                let len = var_len(b, &mut p, stop) as usize;
                p = (p + len).min(stop);
                continue;
            }
            if status & 0x80 == 0 {
                break;
            }
            running = status;
            let kind = status & 0xF0;
            let channel = status & 0x0F;
            let data = if kind == 0xC0 || kind == 0xD0 { 1 } else { 2 };
            if p + data > stop {
                break;
            }
            let d1 = b[p] as i32;
            let d2 = if data > 1 { b[p + 1] as i32 } else { 0 };
            p += data;
            let key = channel as i32 * 128 + d1;
            if kind == 0x90 && d2 > 0 {
                if let Some((start, vel)) = open.remove(&key) {
                    notes.push(MidiNote { beat: start as f64 / division as f64, length: ((tick - start) as f64 / division as f64).max(1.0 / 64.0), key: d1, velocity: vel });
                }
                open.insert(key, (tick, d2));
            } else if kind == 0x80 || (kind == 0x90 && d2 == 0) {
                if let Some((start, vel)) = open.remove(&key) {
                    notes.push(MidiNote { beat: start as f64 / division as f64, length: ((tick - start) as f64 / division as f64).max(1.0 / 64.0), key: d1, velocity: vel });
                }
            }
        }
        for (key, (start, vel)) in open {
            notes.push(MidiNote { beat: start as f64 / division as f64, length: ((tick - start) as f64 / division as f64).max(1.0 / 64.0), key: key % 128, velocity: vel });
        }
    }
    notes.sort_by(|a, b| a.beat.partial_cmp(&b.beat).unwrap_or(std::cmp::Ordering::Equal));
    Some(notes)
}

// ---------------------------------------------------------------------------
// import

/// "D min", "Dm", "F# Major" → root 0..11 and minor; −1 when not readable.
pub fn parse_key(text: &str) -> (i32, bool) {
    let k: String = text.chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect();
    if k.is_empty() {
        return (-1, false);
    }
    let roots = [9, 11, 0, 2, 4, 5, 7]; // A B C D E F G
    let letter = k.chars().next().unwrap().to_ascii_uppercase();
    if !('A'..='G').contains(&letter) {
        return (-1, false);
    }
    let mut root = roots[(letter as u8 - b'A') as usize];
    let mut chars = k.chars();
    chars.next();
    let rest: String = chars.collect();
    let rest = if let Some(r) = rest.strip_prefix('#') {
        root += 1;
        r.to_string()
    } else if let Some(r) = rest.strip_prefix('b') {
        root += 11;
        r.to_string()
    } else if let Some(r) = rest.strip_prefix('♯') {
        root += 1;
        r.to_string()
    } else if let Some(r) = rest.strip_prefix('♭') {
        root += 11;
        r.to_string()
    } else {
        rest
    };
    let rest = rest.to_lowercase();
    let minor = rest == "m" || rest.starts_with("min") || rest == "minor";
    (root % 12, minor)
}

/// BandLab's colour names → 0xFFRRGGBB, 0 for others.
pub fn colour_of(name: &str) -> u32 {
    match name.to_lowercase().as_str() {
        "red" => 0xFFE5_484D,
        "blue" => 0xFF3B_82F6,
        "violet" => 0xFF8B_5CF6,
        "pink" => 0xFFEC_4899,
        "green" => 0xFF22_C55E,
        "yellow" => 0xFFEA_B308,
        _ => 0,
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlxImportOptions {
    /// The .blx's folder (the sample paths are reported relative to it).
    pub folder: String,
    /// The files next to the .blx: relative path → bytes.
    pub files: BTreeMap<String, Vec<u8>>,
}

impl BlxImportOptions {
    fn sample_file(&self, sample: Option<&Sample>, sample_id: &str, region_name: &str, midi: bool) -> Option<String> {
        let fits = |file: &str| {
            let e = ext_of(file);
            if midi {
                midi_ext(&e)
            } else {
                audio_ext(&e)
            }
        };
        let mut wanted = Vec::new();
        if !sample_id.is_empty() {
            wanted.push(sample_id.to_lowercase());
        }
        if let Some(s) = sample {
            if !s.file.is_empty() {
                wanted.push(stem_of(&s.file));
            }
            if !s.name.is_empty() {
                wanted.push(s.name.to_lowercase());
            }
        }
        if !region_name.is_empty() {
            wanted.push(region_name.to_lowercase());
        }
        for w in &wanted {
            for rel in self.files.keys() {
                if fits(rel) && &stem_of(rel) == w {
                    return Some(rel.clone());
                }
            }
        }
        if !sample_id.is_empty() {
            for rel in self.files.keys() {
                if fits(rel) && rel.to_lowercase().contains(&sample_id.to_lowercase()) {
                    return Some(rel.clone());
                }
            }
        }
        None
    }
}

fn seconds_to_ticks(seconds: f64, bpm: f64) -> i64 {
    (seconds.max(0.0) * bpm / 60.0 * 960.0).round() as i64
}

fn fader_of(linear: f64) -> f32 {
    (linear.max(0.0) as f32).min(1.0)
}
fn pan01(pan: f64) -> f32 {
    ((pan + 1.0) * 0.5).clamp(0.0, 1.0) as f32
}

/// Maps a BandLab effect slug to the engine effect kind it corresponds to (or its own normalized name).
pub fn effect_kind(slug: &str) -> String {
    let s = slug.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if s == "compressor" {
        "compressor".into()
    } else if s == "threebandeq" {
        "eq".into()
    } else if s == "bossge7" || has(&["graphiceq", "graphic"]) {
        "parametric_eq".into()
    } else if has(&["reverb", "hall", "plate", "room"]) {
        "reverb".into()
    } else if has(&["delay", "echo"]) {
        "delay".into()
    } else if has(&["chorus"]) {
        "chorus".into()
    } else if has(&["distortion", "overdrive", "fuzz", "drive", "amp", "tube", "crusher"]) {
        "distortion".into()
    } else if has(&["limiter", "maximizer"]) {
        "limiter".into()
    } else {
        kind_name(slug)
    }
}

/// Imports a BandLab project into `sink`.
pub fn import_blx_into<S: ProjectSink>(project: &Project, options: &BlxImportOptions, sink: &mut S) -> FlpImportReport {
    let mut report = FlpImportReport::default();
    let (root, minor) = parse_key(&project.key);
    sink.set_info(SongInfo {
        title: project.title.clone(),
        bpm: project.bpm.clamp(10.0, 522.0),
        numerator: project.numerator.clamp(1, 32),
        denominator: if matches!(project.denominator, 2 | 4 | 8 | 16) { project.denominator } else { 4 },
        key_root: root,
        key_minor: minor,
        ..Default::default()
    });

    sink.set_mixer_insert(MixerInsertInfo { index: 0, name: "Master".into(), volume: fader_of(project.master_volume), ..Default::default() });
    if !project.mastering.is_empty() {
        report.dropped_effect(&format!("BandLab: Mastering preset \"{}\"", project.mastering), 1);
    }
    if project.has_lyrics {
        report.not_reproduced("BandLab: lyrics / notes", 1);
    }

    let samples: BTreeMap<&str, &Sample> = project.samples.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut midi_cache: BTreeMap<String, Option<Vec<MidiNote>>> = BTreeMap::new();

    for (index, track) in project.tracks.iter().enumerate() {
        let ty = track.r#type.to_lowercase();
        let mut midi_regions = 0;
        let mut audio_regions = 0;
        for r in &track.regions {
            match samples.get(r.sample_id.as_str()) {
                Some(s) if s.midi => midi_regions += 1,
                _ => audio_regions += 1,
            }
        }
        let drums = ty.contains("drum");
        let sampler = ty.contains("kit") || ty.contains("sampler") || track.has_sampler_kit;
        let audio = !drums
            && !sampler
            && (ty == "voice" || ty == "audio" || ty.contains("guitar") || ty.contains("bass") || (midi_regions == 0 && audio_regions > 0) || (ty.is_empty() && track.regions.is_empty()));
        let label = if track.name.is_empty() { "Track".to_string() } else { track.name.clone() };
        let sound = if !track.soundbank.is_empty() {
            track.soundbank.clone()
        } else if !track.preset.is_empty() {
            track.preset.clone()
        } else {
            track.name.clone()
        };

        let track_id = sink.add_track(TrackInfo {
            name: track.name.clone(),
            audio,
            muted: track.muted,
            kind: if audio {
                TrackKind::Audio
            } else if drums {
                TrackKind::Drums
            } else {
                TrackKind::Instrument
            },
            arrangement: 0,
        });
        let insert = index + 1;
        let colour = colour_of(&track.color_name);
        let mut insert_info = MixerInsertInfo {
            index: insert,
            name: track.name.clone(),
            volume: fader_of(track.volume),
            pan: track.pan.clamp(-1.0, 1.0) as f32,
            muted: track.muted,
            solo: track.solo,
            colour,
            ..Default::default()
        };

        // The channel: a sampler for audio regions, a named synth/drum kind otherwise.
        let zones: Vec<ZoneInfo> = track
            .regions
            .iter()
            .filter_map(|r| samples.get(r.sample_id.as_str()))
            .filter(|s| !s.midi)
            .map(|s| {
                let path = options.sample_file(Some(s), &s.id, "", false).unwrap_or_else(|| s.file.clone());
                let id = sink.add_sample(SampleInfo { name: s.name.clone(), path: Some(join_path(&options.folder, &path)), ..Default::default() });
                ZoneInfo { sample: id, ..Default::default() }
            })
            .collect();
        let inst_kind = if drums {
            "drum_kit"
        } else if audio {
            "sampler"
        } else if sampler {
            "sampler"
        } else {
            "synth"
        };
        let mut params: Params = BTreeMap::new();
        params.insert("blx_sound".into(), ParamValue::Text(sound.clone()));
        params.insert("blx_preset".into(), ParamValue::Text(track.preset.clone()));
        params.insert("blx_soundbank".into(), ParamValue::Text(track.soundbank.clone()));
        // An audio track's regions make their own clip channels; without regions it keeps one.
        let channel = if audio && !track.regions.is_empty() {
            0
        } else {
            let instrument = sink.add_instrument(InstrumentInfo {
                name: label.clone(),
                kind: inst_kind.into(),
                zones,
                parameters: params,
                ..Default::default()
            });
            sink.add_channel(ChannelInfo {
                name: label.clone(),
                instrument: Some(instrument),
                mixer_track: insert as i32,
                colour,
                muted: track.muted,
                volume: fader_of(track.volume),
                pan: track.pan as f32,
                kind: if audio { "audio_clip".into() } else { "instrument".into() },
                ..Default::default()
            })
        };

        // Effects.
        for fx in &track.effects {
            let mut params: Params = fx.params.iter().map(|(k, v)| (k.clone(), ParamValue::Float(*v))).collect();
            for (k, v) in &fx.text {
                params.insert(k.clone(), ParamValue::Text(v.clone()));
            }
            insert_info.effects.push(EffectInfo {
                name: fx.slug.clone(),
                kind: effect_kind(&fx.slug),
                enabled: !fx.bypass,
                parameters: params,
                state: Vec::new(),
            });
            report.converted(&format!("BandLab effect \"{}\"", fx.slug), 1);
            if fx.automated {
                report.not_reproduced("BandLab: effect automation", 1);
            }
        }
        sink.set_mixer_insert(insert_info);

        // Volume / pan automation lanes.
        for (points, target, name) in [
            (&track.volume_automation, AutomationTarget::MixerVolume { insert }, "Volume"),
            (&track.pan_automation, AutomationTarget::MixerPan { insert }, "Pan"),
        ] {
            if points.is_empty() {
                continue;
            }
            let mut out: Vec<(i64, f32)> = Vec::new();
            for p in points {
                let tick = (p.beat * 960.0).round() as i64;
                let value = match target {
                    AutomationTarget::MixerVolume { .. } => fader_of(p.value),
                    _ => pan01(p.value),
                };
                if let Some(last) = out.last_mut() {
                    if last.0 == tick {
                        *last = (tick, value);
                        continue;
                    }
                }
                out.push((tick, value));
            }
            sink.add_automation(AutomationLane { channel, name: format!("{label} - {name}"), target, muted: false, points: out });
            report.converted(&format!("BandLab: {name} automation (as an automation lane)"), 1);
        }
        if track.reverb_send > 0.0 {
            report.converted("BandLab: shared reverb send (the Simple layout's Reverb)", 1);
        }

        // Regions.
        let mut audio_channels: BTreeMap<String, usize> = BTreeMap::new();
        for region in &track.regions {
            let sample = samples.get(region.sample_id.as_str()).copied();
            let midi = sample.map(|s| s.midi).unwrap_or(!audio);
            let shown = if !region.name.is_empty() {
                region.name.clone()
            } else if let Some(s) = sample.filter(|s| !s.name.is_empty()) {
                s.name.clone()
            } else {
                label.clone()
            };
            let start = seconds_to_ticks(region.start, project.bpm);
            let end = seconds_to_ticks(region.end, project.bpm).max(start + 1);
            let pass = if region.loop_length > 0.0 { seconds_to_ticks(region.loop_length, project.bpm).max(1) } else { end - start };

            if !midi {
                if !audio {
                    report.not_reproduced("BandLab: an audio region on a MIDI track", 1);
                    continue;
                }
                let Some(path) = options.sample_file(sample, &region.sample_id, &region.name, false) else {
                    report.missing_samples += 1;
                    continue;
                };
                let key = format!("{}|{}", path, region.playback_rate);
                let ch = *audio_channels.entry(key).or_insert_with(|| {
                    let sample_id = sink.add_sample(SampleInfo {
                        name: shown.clone(),
                        path: Some(join_path(&options.folder, &path)),
                        ..Default::default()
                    });
                    let instrument = sink.add_instrument(InstrumentInfo {
                        name: shown.clone(),
                        kind: "sampler".into(),
                        zones: vec![ZoneInfo { sample: sample_id, ..Default::default() }],
                        ..Default::default()
                    });
                    sink.add_channel(ChannelInfo {
                        name: shown.clone(),
                        instrument: Some(instrument),
                        mixer_track: insert as i32,
                        colour,
                        kind: "audio_clip".into(),
                        ..Default::default()
                    })
                });
                if (region.playback_rate - 1.0).abs() > 1e-4 {
                    report.converted("BandLab: region playback rate (time stretch)", 1);
                }
                let offset = region.offset / region.playback_rate * project.bpm / 60.0 * 960.0;
                let mut at = start;
                while at < end {
                    let length = pass.min(end - at);
                    sink.add_clip(ClipInfo {
                        kind: ClipKind::Audio,
                        track: track_id,
                        channel: Some(ch),
                        start: at,
                        length,
                        offset: offset.round() as i64,
                        offset_fraction: (offset - offset.round()) as f32,
                        gain: region.gain as f32,
                        pitch: region.pitch_shift.clamp(-12.0, 12.0) as f32,
                        fade_in: if at == start { seconds_to_ticks(region.fade_in, project.bpm) } else { 0 },
                        fade_out: if at + pass >= end { seconds_to_ticks(region.fade_out, project.bpm).min(length) } else { 0 },
                        ..Default::default()
                    });
                    at += pass;
                }
                report.converted(if region.loop_length > 0.0 { "BandLab: looped audio region" } else { "BandLab: audio region" }, 1);
                continue;
            }

            if audio {
                report.not_reproduced("BandLab: a MIDI region on an audio track", 1);
                continue;
            }
            let Some(path) = options.sample_file(sample, &region.sample_id, &region.name, true) else {
                report.missing_samples += 1;
                continue;
            };
            let notes = midi_cache.entry(path.clone()).or_insert_with(|| options.files.get(&path).and_then(|b| read_midi(b)));
            let Some(notes) = notes else {
                report.not_reproduced("BandLab: unreadable MIDI file", 1);
                continue;
            };
            let mut pattern = PatternInfo { name: shown, colour: if colour == 0 { None } else { Some(colour) }, length_ticks: pass, ..Default::default() };
            let offset_beats = region.offset * project.bpm / 60.0;
            for n in notes {
                let at = ((n.beat - offset_beats) * 960.0).round() as i64;
                if at < 0 || at >= pattern.length_ticks {
                    continue;
                }
                pattern.notes.push(NoteInfo {
                    start: at,
                    length: ((n.length * 960.0).round() as i64).clamp(1, (pattern.length_ticks - at).max(1)),
                    key: n.key.clamp(0, 127),
                    velocity: (n.velocity as f32 / 127.0).clamp(0.0, 1.0),
                    channel,
                    ..Default::default()
                });
            }
            pattern.sort_notes();
            let pattern_id = sink.add_pattern(pattern);
            let mut at = start;
            while at < end {
                sink.add_clip(ClipInfo {
                    kind: ClipKind::Pattern,
                    track: track_id,
                    pattern: Some(pattern_id),
                    start: at,
                    length: pass.min(end - at),
                    ..Default::default()
                });
                at += pass;
            }
            report.converted(if region.loop_length > 0.0 { "BandLab: looped MIDI region" } else { "BandLab: MIDI region" }, 1);
        }
        if track.has_patterns {
            report.not_reproduced("BandLab: Drum Machine patterns (their regions' MIDI is imported)", 1);
        }
        if track.has_sampler_kit {
            report.not_reproduced("BandLab: sampler kit sounds (not stored in the project)", 1);
        }
    }
    if project.aux_channels > 1 {
        report.not_reproduced("BandLab: aux channels after the first", project.aux_channels - 1);
    }
    if project.tracks.is_empty() {
        sink.add_pattern(PatternInfo::default());
    }
    report
}

fn join_path(folder: &str, rel: &str) -> String {
    if folder.is_empty() {
        rel.to_string()
    } else {
        format!("{}/{}", folder.trim_end_matches('/'), rel)
    }
}

/// Imports a `.blx` into a fresh `MemoryProject`.
pub fn import_blx(bytes: &[u8], options: &BlxImportOptions) -> Result<(MemoryProject, FlpImportReport), String> {
    let project = parse_project(bytes)?;
    let mut out = MemoryProject::new();
    let report = import_blx_into(&project, options, &mut out);
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midi_file() -> Vec<u8> {
        // one track, one note (key 60, 1 beat) at beat 0, division 96
        let track: Vec<u8> = vec![
            0x00, 0x90, 60, 100, // note on
            0x60, 0x80, 60, 0, // 96 ticks later: note off
            0x00, 0xFF, 0x2F, 0x00,
        ];
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&96u16.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }

    fn blx_json() -> Vec<u8> {
        r#"{
          "song": { "name": "Band" },
          "key": "D min",
          "volume": 0.5,
          "metronome": { "bpm": 100, "signature": { "notesCount": 3, "noteValue": 4 } },
          "samples": [
            { "id": "s1", "name": "loop", "file": "loop.wav" },
            { "id": "m1", "name": "riff", "file": "riff.mid", "isMidi": true }
          ],
          "tracks": [
            {
              "id": "t1", "name": "Audio", "type": "audio", "order": 0, "volume": 1, "pan": -0.5,
              "colorName": "blue",
              "effects": [ { "slug": "compressor", "params": { "threshold": -20, "ratio": 4 } } ],
              "automation": { "volume": [ { "position": 0, "value": 0.5 }, { "position": 4, "value": 1 } ] },
              "auxSends": [ { "sendLevel": 0.25 } ],
              "regions": [ { "id": "r1", "name": "take", "sampleId": "s1", "startPosition": 1, "endPosition": 3,
                             "sampleOffset": 0.5, "gain": 0.8, "fadeIn": 0.1, "pitchShift": 2, "playbackRate": 1 } ]
            },
            {
              "id": "t2", "name": "Synth", "type": "instrument", "order": 1, "volume": 0.8, "pan": 0.25,
              "soundbank": "Analog Saw",
              "regions": [ { "id": "r2", "name": "riff", "sampleId": "m1", "startPosition": 0, "endPosition": 4,
                             "loopLength": 1 } ]
            }
          ]
        }"#
        .as_bytes()
        .to_vec()
    }

    #[test]
    fn json_reader_handles_the_shapes_blx_uses() {
        let j = parse_json(br#"{"a":[1,2.5,true,null,"x\n"],"b":{"c":-3}}"#).unwrap();
        assert_eq!(j.num_field("b", 0.0), 0.0);
        if let Some(Json::Arr(items)) = j.get("a") {
            assert_eq!(items.len(), 5);
            assert_eq!(items[1], Json::Num(2.5));
            assert_eq!(items[4], Json::Str("x\n".into()));
        } else {
            panic!("array");
        }
    }

    #[test]
    fn parses_a_revision() {
        let p = parse_project(&blx_json()).unwrap();
        assert_eq!(p.title, "Band");
        assert_eq!(p.bpm, 100.0);
        assert_eq!((p.numerator, p.denominator), (3, 4));
        assert_eq!(p.samples.len(), 2);
        assert!(p.samples[1].midi);
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0].regions.len(), 1);
        assert_eq!(p.tracks[0].effects[0].slug, "compressor");
        assert_eq!(p.tracks[0].volume_automation.len(), 2);
        assert_eq!(p.tracks[1].regions[0].loop_length, 1.0);
    }

    // lynx-oracle-tests blx190jr_json_and_keys_array_wrapped: the revision may sit inside a JSON array
    #[test]
    fn a_revision_wrapped_in_an_array_is_found() {
        let revision = blx_json();
        let mut wrapped = b"[".to_vec();
        wrapped.extend_from_slice(&revision);
        wrapped.push(b']');
        let p = parse_project(&wrapped).unwrap();
        assert_eq!(p.title, "Band");
        assert_eq!(p.tracks.len(), 2);

        // and below an object too: { "data": { "revision": [ ... ] } }
        let mut nested = br#"{"data":{"revision":["#.to_vec();
        nested.extend_from_slice(&revision);
        nested.extend_from_slice(b"]}}");
        let p = parse_project(&nested).unwrap();
        assert_eq!(p.title, "Band");
        assert_eq!(p.samples.len(), 2);
    }

    #[test]
    fn imports_tracks_clips_patterns_effects_and_automation() {
        let mut options = BlxImportOptions { folder: "/proj".into(), ..Default::default() };
        options.files.insert("loop.wav".into(), vec![1, 2, 3]);
        options.files.insert("riff.mid".into(), midi_file());
        let (song, report) = import_blx(&blx_json(), &options).unwrap();
        assert_eq!(song.info.title, "Band");
        assert_eq!(song.info.key_root, 2);
        assert!(song.info.key_minor);
        assert_eq!(song.tracks.len(), 2);
        assert_eq!(song.channels.len(), 2);
        assert_eq!(song.samples.len(), 2);
        assert_eq!(song.instruments[0].kind, "sampler");
        assert_eq!(song.instruments[1].kind, "synth");

        // Audio region: 1..3 s at 100 BPM = 1600..4800 ticks.
        let audio = song.clips.iter().find(|c| c.kind == ClipKind::Audio).unwrap();
        assert_eq!(audio.start, 1600);
        assert_eq!(audio.length, 3200);
        assert_eq!(audio.gain, 0.8);

        // MIDI region loops: 4 beats long, loop 1 beat -> 4 pattern clips, note from the MIDI file.
        assert_eq!(song.patterns.len(), 1);
        assert_eq!(song.patterns[0].notes.len(), 1);
        assert_eq!(song.patterns[0].notes[0].key, 60);
        assert_eq!(song.clips.iter().filter(|c| c.kind == ClipKind::Pattern).count(), 4);

        assert_eq!(song.mixer_inserts.len(), 3);
        assert_eq!(song.mixer_inserts[1].effects[0].kind, "compressor");
        assert_eq!(song.mixer_inserts[1].effects[0].parameters["threshold"], ParamValue::Float(-20.0));
        assert_eq!(song.automations.len(), 1);
        assert_eq!(song.automations[0].points[1], (3840, 1.0));
        assert!(report.converted.contains_key("BandLab effect \"compressor\""));
    }

    // Blx190jrTests.inc blx190jr_missing_and_found_files
    #[test]
    fn missing_sample_files_are_counted_and_the_song_still_imports() {
        // nothing next to the .blx: the audio region and the MIDI region are both missing
        let empty = BlxImportOptions { folder: "/proj".into(), ..Default::default() };
        let (song, report) = import_blx(&blx_json(), &empty).unwrap();
        assert_eq!(report.missing_samples, 2);
        assert_eq!(song.tracks.len(), 2);

        // the audio file found, the MIDI one still missing
        let mut half = BlxImportOptions { folder: "/proj".into(), ..Default::default() };
        half.files.insert("loop.wav".into(), vec![1, 2, 3]);
        let (_, report) = import_blx(&blx_json(), &half).unwrap();
        assert_eq!(report.missing_samples, 1);

        // a MIDI file that cannot be read is reported, not counted as missing
        let mut bad = BlxImportOptions { folder: "/proj".into(), ..Default::default() };
        bad.files.insert("loop.wav".into(), vec![1, 2, 3]);
        bad.files.insert("riff.mid".into(), b"not a midi file".to_vec());
        let (_, report) = import_blx(&blx_json(), &bad).unwrap();
        assert_eq!(report.missing_samples, 0);
        assert_eq!(report.not_reproduced.get("BandLab: unreadable MIDI file"), Some(&1));
    }
}

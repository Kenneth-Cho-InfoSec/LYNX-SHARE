//! Port of `core/LoopStarter.cpp` / `.h`: the Loop Starter generator's pure logic.
//!
//! The FL random generator, the two FL JSON files (genres and presets), the LYNX built-in
//! configuration and patterns, the step-token tables, the lane notes, the sample classifier and
//! library, and the plan generation / application to a song. No JUCE here: the caller passes file
//! contents and paths in.

use std::collections::BTreeMap;

use lynx_core::song::{
    ChannelDef, Clip, InstrumentKind, Note, Song,
    meter::TICKS_PER_STEP,
    pattern::Pattern,
};

// ---------------------------------------------------------------------------------------------------------------------
// FL's random generator
// ---------------------------------------------------------------------------------------------------------------------

/// FL's random generator (toolbox.py `rand_int`): the same seed gives the same numbers as FL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlRand {
    s0: u64,
    s1: u64,
}

fn rotl(x: u64, k: u32) -> u64 {
    x.wrapping_shl(k) | (x >> (32 - k))
}

impl FlRand {
    pub fn new(seed: u64) -> Self {
        let s1 = ((seed as u128 * 75 + 74) % 65537) as u64;
        Self { s0: seed, s1 }
    }

    /// 0 .. 2^31-1
    pub fn next_int(&mut self) -> u32 {
        let result = (self.s0.wrapping_mul(2654435771) & 0x7FFF_FFFF) as u32;
        let a = self.s0;
        let b = self.s1 ^ self.s0;
        self.s0 = (rotl(a, 26) ^ b ^ (b << 9)) & 0xFFFF_FFFF;
        self.s1 = rotl(b, 13) & 0xFFFF_FFFF;
        result
    }

    /// `rand_uniform`: next_int / 2^31
    pub fn uniform(&mut self) -> f64 {
        self.next_int() as f64 / 2147483648.0
    }

    /// `rand_tri` (mode 0..1, curvature >= 1): a triangular-ish draw in 0..1 peaking at `mode`.
    pub fn triangular(&mut self, mode: f64, curvature: i32) -> f64 {
        let mut x = self.uniform();
        for _ in 0..curvature.max(1) {
            x = if x <= mode {
                (x * mode).sqrt()
            } else {
                1.0 - ((mode - 1.0) * (x - 1.0)).sqrt()
            };
        }
        x
    }

    /// Fisher-Yates, as `shuffle` (FL uses Python's unseeded shuffle, so this is not reproducible with FL).
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.next_int() as usize % (i + 1);
            v.swap(i, j);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The configuration (FL's genres.lstj)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KitSlot {
    pub label: String,
    /// one-shot categories, first = preferred ("snare", "clap")
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Genre {
    pub id: String,
    pub label: String,
    pub weight: f64,
    /// category -> weight (kept / blank odds)
    pub kit: Vec<(String, f64)>,
    /// kit size [min, max]; max < 0 = none
    pub size_min: i32,
    pub size_max: i32,
    pub default_tempo: f64,
    pub tempo_min: f64,
    pub tempo_max: f64,
    pub default_swing: f64,
    /// the template's Sampler "Drum" channels
    pub kit_slots: Vec<KitSlot>,
    /// FL lists only genres with "loops" or "oneshots" content
    pub has_content: bool,
}

impl Genre {
    pub fn kit_weight(&self, category: &str) -> f64 {
        self.kit
            .iter()
            .find(|(c, _)| c == category)
            .map_or(-1.0, |(_, w)| *w)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub genres: Vec<Genre>,
    pub default_genre: String,
    /// same_sample_block_count.oneshot: a re-roll avoids the last N samples
    pub same_sample_block_count: i32,
    pub from_fl: bool,
}

impl Config {
    pub fn find(&self, id: &str) -> Option<&Genre> {
        self.genres.iter().find(|g| g.id == id)
    }

    /// The genre picker's entries, in the file's order.
    pub fn listed(&self) -> Vec<&Genre> {
        self.genres.iter().filter(|g| g.has_content).collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// A small JSON reader (the two FL files only)
// ---------------------------------------------------------------------------------------------------------------------

mod json {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Json {
        Null,
        Bool(bool),
        Number(f64),
        Str(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn is_array(&self) -> bool {
            matches!(self, Json::Array(_))
        }
        pub fn is_object(&self) -> bool {
            matches!(self, Json::Object(_))
        }
        pub fn as_str(&self) -> Option<&str> {
            if let Json::Str(s) = self { Some(s) } else { None }
        }
        pub fn as_f64(&self) -> Option<f64> {
            if let Json::Number(n) = self { Some(*n) } else { None }
        }
        pub fn items(&self) -> &[Json] {
            if let Json::Array(items) = self { items } else { &[] }
        }
        pub fn members(&self) -> &[(String, Json)] {
            if let Json::Object(members) = self { members } else { &[] }
        }
    }

    /// Skip whitespace and (JSONC) comments. False when a block comment is not closed.
    fn space(text: &[u8], pos: &mut usize) -> bool {
        loop {
            while *pos < text.len() && matches!(text[*pos], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                *pos += 1;
            }
            if text.get(*pos) != Some(&b'/') {
                return true;
            }
            match text.get(*pos + 1) {
                Some(b'/') => {
                    *pos += 2;
                    while *pos < text.len() && text[*pos] != b'\n' {
                        *pos += 1;
                    }
                }
                Some(b'*') => {
                    *pos += 2;
                    loop {
                        if *pos + 1 >= text.len() {
                            return false;
                        }
                        if text[*pos] == b'*' && text[*pos + 1] == b'/' {
                            *pos += 2;
                            break;
                        }
                        *pos += 1;
                    }
                }
                // a lone '/' is not a comment: leave it to the value parser to reject
                _ => return true,
            }
        }
    }

    fn literal(text: &[u8], pos: &mut usize, word: &[u8]) -> bool {
        if text[*pos..].starts_with(word) {
            *pos += word.len();
            true
        } else {
            false
        }
    }

    fn hex4(text: &[u8], pos: &mut usize) -> Option<u32> {
        if *pos + 4 > text.len() {
            return None;
        }
        let mut out = 0u32;
        for _ in 0..4 {
            let c = text[*pos];
            *pos += 1;
            out <<= 4;
            out |= match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => return None,
            };
        }
        Some(out)
    }

    fn push_char(out: &mut Vec<u8>, cp: u32) {
        let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
        let mut buf = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }

    fn string(text: &[u8], pos: &mut usize) -> Option<String> {
        if text.get(*pos) != Some(&b'"') {
            return None;
        }
        *pos += 1;
        let mut out: Vec<u8> = Vec::new();
        while *pos < text.len() {
            let c = text[*pos];
            *pos += 1;
            if c == b'"' {
                return Some(String::from_utf8_lossy(&out).into_owned());
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let e = *text.get(*pos)?;
            *pos += 1;
            match e {
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                b'/' => out.push(b'/'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'u' => {
                    let mut cp = hex4(text, pos)?;
                    if (0xD800..0xDC00).contains(&cp) && text[*pos..].starts_with(b"\\u") {
                        *pos += 2;
                        let lo = hex4(text, pos)?;
                        if (0xDC00..0xE000).contains(&lo) {
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        } else {
                            // an unpaired high surrogate, then the second code point on its own
                            push_char(&mut out, cp);
                            cp = lo;
                        }
                    }
                    push_char(&mut out, cp);
                }
                _ => return None,
            }
        }
        None
    }

    /// A JSON number: `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`.
    fn number(text: &[u8], pos: &mut usize) -> Option<Json> {
        let start = *pos;
        let mut p = *pos;
        if text.get(p) == Some(&b'-') {
            p += 1;
        }
        match text.get(p) {
            Some(b'0') => p += 1,
            Some(b'1'..=b'9') => {
                p += 1;
                while matches!(text.get(p), Some(b'0'..=b'9')) {
                    p += 1;
                }
            }
            _ => return None,
        }
        if text.get(p) == Some(&b'.') {
            p += 1;
            if !matches!(text.get(p), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(text.get(p), Some(b'0'..=b'9')) {
                p += 1;
            }
        }
        if matches!(text.get(p), Some(b'e' | b'E')) {
            p += 1;
            if matches!(text.get(p), Some(b'+' | b'-')) {
                p += 1;
            }
            if !matches!(text.get(p), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(text.get(p), Some(b'0'..=b'9')) {
                p += 1;
            }
        }
        let raw = std::str::from_utf8(&text[start..p]).ok()?;
        let n = raw.parse::<f64>().ok()?;
        *pos = p;
        Some(Json::Number(n))
    }

    fn value(text: &[u8], pos: &mut usize, depth: i32) -> Option<Json> {
        if depth > 64 {
            return None;
        }
        if !space(text, pos) {
            return None;
        }
        let c = *text.get(*pos)?;
        if c == b'{' {
            *pos += 1;
            if !space(text, pos) {
                return None;
            }
            let mut members = Vec::new();
            if text.get(*pos) == Some(&b'}') {
                *pos += 1;
                return Some(Json::Object(members));
            }
            loop {
                if !space(text, pos) {
                    return None;
                }
                let key = string(text, pos)?;
                if !space(text, pos) {
                    return None;
                }
                if text.get(*pos) != Some(&b':') {
                    return None;
                }
                *pos += 1;
                let member = value(text, pos, depth + 1)?;
                members.push((key, member));
                if !space(text, pos) {
                    return None;
                }
                match text.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b'}') => {
                        *pos += 1;
                        return Some(Json::Object(members));
                    }
                    _ => return None,
                }
            }
        }
        if c == b'[' {
            *pos += 1;
            if !space(text, pos) {
                return None;
            }
            let mut items = Vec::new();
            if text.get(*pos) == Some(&b']') {
                *pos += 1;
                return Some(Json::Array(items));
            }
            loop {
                items.push(value(text, pos, depth + 1)?);
                if !space(text, pos) {
                    return None;
                }
                match text.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b']') => {
                        *pos += 1;
                        return Some(Json::Array(items));
                    }
                    _ => return None,
                }
            }
        }
        if c == b'"' {
            return string(text, pos).map(Json::Str);
        }
        if literal(text, pos, b"true") {
            return Some(Json::Bool(true));
        }
        if literal(text, pos, b"false") {
            return Some(Json::Bool(false));
        }
        if literal(text, pos, b"null") {
            return Some(Json::Null);
        }
        number(text, pos)
    }

    /// The whole text as one JSON value (trailing space allowed, anything else is an error).
    pub fn parse(text: &str) -> Option<Json> {
        let bytes = text.as_bytes();
        let mut pos = 0;
        // a UTF-8 BOM from a Windows-written file
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            pos = 3;
        }
        let v = value(bytes, &mut pos, 0)?;
        if !space(bytes, &mut pos) {
            return None;
        }
        if pos != bytes.len() { None } else { Some(v) }
    }
}

use json::Json;

fn number(j: Option<&Json>, fallback: f64) -> f64 {
    j.and_then(Json::as_f64).unwrap_or(fallback)
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace())
}

fn split_categories(entry: &str) -> Vec<String> {
    entry
        .split('|')
        .map(trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// FL's genres.lstj; `None` when it is not one.
pub fn parse_config(text: &str) -> Option<Config> {
    let root = json::parse(text)?;
    if !root.is_object() {
        return None;
    }
    let genres = root.get("genres")?;
    if !genres.is_object() {
        return None;
    }

    let mut config = Config { from_fl: true, same_sample_block_count: 3, ..Default::default() };
    if let Some(d) = root.get("default_genre").and_then(Json::as_str) {
        config.default_genre = d.to_string();
    }
    if let Some(b) = root.get("same_sample_block_count").filter(|b| b.is_object()) {
        config.same_sample_block_count = number(b.get("oneshot"), 3.0) as i32;
    }
    let tag_map = root.get("tag_map");

    for (id, g) in genres.members() {
        if !g.is_object() {
            continue;
        }
        let mut genre = Genre { id: id.clone(), label: id.clone(), weight: 1.0, default_tempo: 120.0, ..Default::default() };
        // the picker shows tag_map[genre].label
        if let Some(tag) = tag_map.and_then(|t| t.get(id)) {
            if let Some(label) = tag.get("label").and_then(Json::as_str) {
                genre.label = label.to_string();
            }
        }
        genre.weight = number(g.get("weight"), 1.0);
        if let Some(kit) = g.get("kit").filter(|k| k.is_object()) {
            for (c, w) in kit.members() {
                genre.kit.push((c.clone(), w.as_f64().unwrap_or(1.0)));
            }
        }
        if let Some(size) = g.get("size").filter(|s| s.is_array()) {
            let items = size.items();
            if let Some(first) = items.first().and_then(Json::as_f64) {
                genre.size_min = first as i32;
            }
            if let Some(second) = items.get(1).and_then(Json::as_f64) {
                genre.size_max = second as i32;
            }
        }
        genre.default_tempo = number(g.get("default_tempo"), 120.0);
        if let Some(range) = g.get("tempo_range").filter(|r| r.is_array() && r.items().len() == 2) {
            genre.tempo_min = number(range.items().first(), 0.0);
            genre.tempo_max = number(range.items().get(1), 0.0);
        }
        genre.default_swing = number(g.get("default_swing"), 0.0);
        // FL lists a genre only when its "content" has loops or one-shots
        genre.has_content = g
            .get("content")
            .filter(|c| c.is_array())
            .is_some_and(|c| c.items().iter().any(|c| matches!(c.as_str(), Some("loops" | "oneshots"))));

        // the FL Studio template's kit channels (Sampler / Drum), their categories from oneshot_channels
        let oneshots = g.get("oneshot_channels");
        if let Some(templates) = g.get("templates").filter(|t| t.is_array()) {
            for t in templates.items() {
                if t.get("host").and_then(Json::as_str) != Some("FLS") {
                    continue;
                }
                if let Some(channels) = t.get("channels").filter(|c| c.is_array()) {
                    for c in channels.items() {
                        if c.get("tool").and_then(Json::as_str) != Some("Drum") {
                            continue;
                        }
                        let Some(label) = c.get("label").and_then(Json::as_str) else {
                            continue;
                        };
                        let mut slot = KitSlot { label: label.to_string(), options: Vec::new() };
                        if let Some(options) = oneshots
                            .and_then(|o| o.get(label))
                            .and_then(|oc| oc.get("options"))
                            .filter(|o| o.is_array())
                        {
                            for o in options.items() {
                                if let Some(s) = o.as_str() {
                                    slot.options.push(s.to_string());
                                }
                            }
                        }
                        if !slot.options.is_empty() {
                            genre.kit_slots.push(slot);
                        }
                    }
                }
                break;
            }
        }
        config.genres.push(genre);
    }

    if config.genres.is_empty() {
        return None;
    }
    if config.find(&config.default_genre).is_none() {
        config.default_genre = config.genres[0].id.clone();
    }
    Some(config)
}

/// LYNX's own configuration (no FL installation).
pub fn builtin_config() -> Config {
    struct Row {
        id: &'static str,
        label: &'static str,
        tempo: f64,
        lo: f64,
        hi: f64,
    }
    const ROWS: [Row; 8] = [
        Row { id: "boom bap", label: "Boom bap", tempo: 90.0, lo: 84.0, hi: 96.0 },
        Row { id: "drill", label: "Drill", tempo: 142.0, lo: 138.0, hi: 146.0 },
        Row { id: "edm", label: "EDM", tempo: 126.0, lo: 122.0, hi: 128.0 },
        Row { id: "hip hop", label: "Hip hop", tempo: 92.0, lo: 86.0, hi: 100.0 },
        Row { id: "house", label: "House", tempo: 124.0, lo: 120.0, hi: 126.0 },
        Row { id: "lo-fi", label: "Lo-fi", tempo: 80.0, lo: 70.0, hi: 90.0 },
        Row { id: "techno", label: "Techno", tempo: 130.0, lo: 126.0, hi: 134.0 },
        Row { id: "trap", label: "Trap", tempo: 140.0, lo: 135.0, hi: 146.0 },
    ];
    let mut config = Config { default_genre: "edm".to_string(), same_sample_block_count: 3, ..Default::default() };
    for r in ROWS {
        let kit = [("kick", 1.0), ("snare", 1.0), ("clap", 0.8), ("closed hat", 1.0), ("open hat", 0.7), ("percussion", 0.6)];
        let slots: [(&str, &[&str]); 6] = [
            ("Kit 1", &["kick"]),
            ("Kit 2", &["snare", "clap"]),
            ("Kit 3", &["closed hat"]),
            ("Kit 4", &["open hat"]),
            ("Kit 5", &["clap", "snare"]),
            ("Kit 6", &["percussion", "shaker"]),
        ];
        config.genres.push(Genre {
            id: r.id.to_string(),
            label: r.label.to_string(),
            weight: 1.0,
            kit: kit.iter().map(|(c, w)| (c.to_string(), *w)).collect(),
            size_min: 4,
            size_max: -1,
            default_tempo: r.tempo,
            tempo_min: r.lo,
            tempo_max: r.hi,
            default_swing: 0.0,
            kit_slots: slots
                .iter()
                .map(|(label, options)| KitSlot {
                    label: label.to_string(),
                    options: options.iter().map(|o| o.to_string()).collect(),
                })
                .collect(),
            has_content: true,
        });
    }
    config
}

// ---------------------------------------------------------------------------------------------------------------------
// The presets
// ---------------------------------------------------------------------------------------------------------------------

/// One bar of a preset lane: 16 tokens per string (FL's `rhythm_strs` etc.); empty = not given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaneBar {
    pub rhythm: String,
    pub repeat: String,
    pub shift: String,
    pub oct: String,
    pub note: String,
    pub vel: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    /// the categories this lane plays ("ghost snare|clap" -> 2)
    pub kit: Vec<String>,
    pub main: LaneBar,
    /// the preset's per-bar variants ("refs"); empty = one bar
    pub bars: Vec<LaneBar>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    pub genre: String,
    pub weight: f64,
    pub lanes: Vec<Lane>,
}

impl Preset {
    /// The lane whose first category matches, else any lane that plays it.
    pub fn lane_for(&self, category: &str) -> Option<&Lane> {
        if let Some(l) = self.lanes.iter().find(|l| l.kit.first().is_some_and(|k| k == category)) {
            return Some(l);
        }
        self.lanes.iter().find(|l| l.kit.iter().any(|k| k == category))
    }
}

fn strings(j: Option<&Json>) -> Vec<String> {
    j.filter(|j| j.is_array())
        .map(|j| j.items().iter().map(|i| i.as_str().unwrap_or("").to_string()).collect())
        .unwrap_or_default()
}

/// FL's "<genre> presets.lstj" (a JSON object of presets).
pub fn parse_presets(text: &str) -> Vec<Preset> {
    let mut out = Vec::new();
    let Some(root) = json::parse(text) else {
        return out;
    };
    if !root.is_object() {
        return out;
    }
    for (name, p) in root.members() {
        if !p.is_object() {
            continue;
        }
        let mut preset = Preset { name: name.clone(), weight: number(p.get("weight"), 1.0), ..Default::default() };
        if let Some(g) = p.get("genre").and_then(Json::as_str) {
            preset.genre = g.to_string();
        }
        let kit = strings(p.get("kit"));
        let rhythm = strings(p.get("rhythm_strs"));
        let repeat = strings(p.get("repeat_strs"));
        let shift = strings(p.get("shift_strs"));
        let oct = strings(p.get("oct_strs"));
        let note = strings(p.get("note_strs"));
        let vel = strings(p.get("vel_strs"));
        let refs = p.get("refs");

        for i in 0..kit.len().min(rhythm.len()) {
            let at = |v: &[String]| v.get(i).cloned().unwrap_or_default();
            let mut lane = Lane {
                kit: split_categories(&kit[i]),
                main: LaneBar {
                    rhythm: rhythm[i].clone(),
                    repeat: at(&repeat),
                    shift: at(&shift),
                    oct: at(&oct),
                    note: at(&note),
                    vel: at(&vel),
                },
                bars: Vec::new(),
            };
            // refs[kit entry]: {rhythm: [bar strings], repeat: [...], ...} -- the preset's per-bar variants
            if let Some(r) = refs.filter(|r| r.is_object()).and_then(|r| r.get(&kit[i])) {
                let bars = strings(r.get("rhythm"));
                let rp = strings(r.get("repeat"));
                let sh = strings(r.get("shift"));
                let oc = strings(r.get("oct"));
                let no = strings(r.get("note"));
                let ve = strings(r.get("vel"));
                for b in 0..bars.len() {
                    let bt = |v: &[String]| v.get(b).cloned().unwrap_or_default();
                    let mut bar = LaneBar { rhythm: bars[b].clone(), repeat: bt(&rp), shift: bt(&sh), oct: bt(&oc), note: bt(&no), vel: bt(&ve) };
                    if bar.rhythm.is_empty() {
                        bar = lane.main.clone();
                    }
                    lane.bars.push(bar);
                }
            }
            if !lane.kit.is_empty() {
                preset.lanes.push(lane);
            }
        }
        if !preset.lanes.is_empty() {
            out.push(preset);
        }
    }
    out
}

/// LYNX's own patterns for a genre (used when FL has no preset file for it, or without FL).
pub fn builtin_presets(genre_id: &str) -> Vec<Preset> {
    struct Row {
        style: &'static str,
        kick: &'static str,
        snare: &'static str,
        clap: &'static str,
        hat: &'static str,
        open: &'static str,
        perc: &'static str,
        hat_vel: &'static str,
    }
    const ROWS: [Row; 8] = [
        Row { style: "four", kick: ">```>```>```>```", snare: "````````````````", clap: "````>```````>```", hat: ">`>`>`>`>`>`>`>`", open: "``>```>```>```>`", perc: "``````>```````>`", hat_vel: "9393939393939393" },
        Row { style: "four", kick: ">```>```>```>```", snare: "````>```````>```", clap: "````````````````", hat: "``>```>```>```>`", open: "``>```>```>```>`", perc: "```>``>````>``>`", hat_vel: "7777777777777777" },
        Row { style: "four", kick: ">```>```>```>``>", snare: "````````````````", clap: "````>```````>```", hat: ">>>>>>>>>>>>>>>>", open: "``>```>```>```>`", perc: "``````````>`````", hat_vel: "b5a5b5a5b5a5b5a5" },
        Row { style: "boom", kick: ">``````>`>``````", snare: "````>```````>```", clap: "````````````````", hat: ">`>`>`>`>`>`>`>`", open: "``````````````>`", perc: "```````>````````", hat_vel: "9595959595959595" },
        Row { style: "boom", kick: ">``````>``>`>```", snare: "````>```````>``>", clap: "````````````````", hat: ">`>`>`>`>`>`>`>`", open: "``````>`````````", perc: "``````````````>`", hat_vel: "a6a6a6a6a6a6a6a6" },
        Row { style: "trap", kick: ">`````````>`````", snare: "````````>```````", clap: "````````>```````", hat: ">`>`>`>`>`>>>`>`", open: "``````````````>`", perc: "```>```````>````", hat_vel: "7777777777777777" },
        Row { style: "trap", kick: ">``````>``>`````", snare: "````````>```````", clap: "````````>```````", hat: ">>>>>`>`>`>>>>>`", open: "``````````>`````", perc: "``````````````>`", hat_vel: "a7a7a7a7a7a7a7a7" },
        Row { style: "half", kick: ">`````````>``>``", snare: "````````>```````", clap: "````````>``````>", hat: ">`>`>`>`>`>`>`>`", open: "``````>`````````", perc: "`````>````````>`", hat_vel: "8686868686868686" },
    ];
    let mut style = "four";
    if matches!(genre_id, "boom bap" | "hip hop" | "lo-fi" | "r&b") {
        style = "boom";
    } else if matches!(genre_id, "trap" | "phonk" | "drill") {
        style = "trap";
    } else if matches!(genre_id, "dubstep" | "d&b") {
        style = "half";
    }

    let mut out = Vec::new();
    let mut n = 0;
    for r in ROWS {
        if style != r.style && !(style == "half" && r.style == "trap") {
            continue;
        }
        n += 1;
        let mut p = Preset { name: format!("LYNX {style} {n}"), genre: genre_id.to_string(), weight: 1.0, lanes: Vec::new() };
        let mut lane = |kit: &[&str], rhythm: &str, vel: Option<&str>| {
            let mut l = Lane { kit: kit.iter().map(|k| k.to_string()).collect(), ..Default::default() };
            l.main.rhythm = rhythm.to_string();
            if let Some(v) = vel {
                l.main.vel = v.to_string();
            }
            p.lanes.push(l);
        };
        lane(&["kick", "sub kick"], r.kick, None);
        lane(&["snare", "rim"], r.snare, None);
        lane(&["clap", "ghost snare"], r.clap, None);
        lane(&["closed hat", "extra hat"], r.hat, Some(r.hat_vel));
        lane(&["open hat", "ride", "crash"], r.open, None);
        lane(&["percussion", "shaker", "tom", "hand drums", "cowbell"], r.perc, None);
        out.push(p);
    }
    out
}

/// The preset file name FL loads for a genre.
pub fn preset_file_name(genre_id: &str) -> String {
    format!("{genre_id} presets.lstj")
}

// ---------------------------------------------------------------------------------------------------------------------
// The steps
// ---------------------------------------------------------------------------------------------------------------------

/// The pattern length of a generated loop (bars).
pub const LOOP_BARS: i32 = 4;

fn token_index(t: char) -> i32 {
    if t.is_ascii_digit() {
        t as i32 - '0' as i32
    } else if t.is_ascii_lowercase() {
        10 + (t as i32 - 'a' as i32)
    } else {
        -1
    }
}

/// Velocity states 72..124 step 4 (/128, default state 7).
pub fn velocity_of_token(token: char) -> f32 {
    let mut state = token_index(token);
    if !(0..=13).contains(&state) {
        state = 7;
    }
    (72 + 4 * state) as f32 / 128.0
}

/// Shift states a..x = 0..23/24 of a step.
pub fn shift_of_token(token: char) -> f64 {
    if !('a'..='x').contains(&token) {
        return 0.0;
    }
    (token as u8 - b'a') as f64 / 24.0
}

/// Octave q/r/s = -1/0/+1.
pub fn octave_of_token(token: char) -> i32 {
    match token {
        'q' => -1,
        's' => 1,
        _ => 0,
    }
}

/// Note 0..b = semitones.
pub fn semitone_of_token(token: char) -> i32 {
    let s = token_index(token);
    if (0..=11).contains(&s) { s } else { 0 }
}

/// Repeat states 1..7 = a hit every {0.75, 2/3, 0.5, 0.375, 1/3, 0.25, 1/6} of a step; 1 = no repeat.
pub fn repeat_proportion_of_token(token: char) -> f64 {
    const PROPORTIONS: [f64; 8] = [1.0, 0.75, 2.0 / 3.0, 0.5, 0.375, 1.0 / 3.0, 0.25, 1.0 / 6.0];
    let s = token_index(token);
    if (0..8).contains(&s) { PROPORTIONS[s as usize] } else { 1.0 }
}

/// The lane's notes on `bars` bars (bar b plays the lane's variant b % its count) for a channel at `key`.
pub fn lane_notes(lane: &Lane, bars: i32, channel: i32, key: i32) -> Vec<Note> {
    #[derive(Clone, Copy)]
    struct Hit {
        start: i64,
        vel: f32,
        key: i32,
        repeat: f64,
    }
    let mut hits: Vec<Hit> = Vec::new();
    let bars = bars.max(1);
    let mut bar_ticks = 16 * TICKS_PER_STEP;

    for b in 0..bars {
        let bar = if lane.bars.is_empty() { &lane.main } else { &lane.bars[b as usize % lane.bars.len()] };
        let steps = bar.rhythm.len();
        if steps == 0 {
            continue;
        }
        bar_ticks = steps as i64 * TICKS_PER_STEP;
        let token = |s: &str, fallback: &str, i: usize| -> char {
            let use_ = if s.len() == steps { s } else { fallback };
            use_.as_bytes().get(i).map(|&b| b as char).unwrap_or('.')
        };
        for i in 0..steps {
            if bar.rhythm.as_bytes()[i] != b'>' {
                continue;
            }
            let shift = shift_of_token(token(&bar.shift, &lane.main.shift, i));
            hits.push(Hit {
                start: b as i64 * bar_ticks + i as i64 * TICKS_PER_STEP + (TICKS_PER_STEP as f64 * shift) as i64,
                vel: velocity_of_token(token(&bar.vel, &lane.main.vel, i)),
                key: (key + 12 * octave_of_token(token(&bar.oct, &lane.main.oct, i)) + semitone_of_token(token(&bar.note, &lane.main.note, i)))
                    .clamp(0, 127),
                repeat: repeat_proportion_of_token(token(&bar.repeat, &lane.main.repeat, i)),
            });
        }
    }

    let mut notes = Vec::new();
    let end = bars as i64 * bar_ticks;
    for i in 0..hits.len() {
        let h = hits[i];
        let next = hits.get(i + 1).map_or(end, |n| n.start);
        let mut add = |at: i64, len: i64| {
            notes.push(Note { start: at, length: len.max(1), channel, key: h.key, velocity: h.vel, ..Default::default() });
        };
        if h.repeat >= 1.0 {
            add(h.start, TICKS_PER_STEP.min((next - h.start).max(1)));
            continue;
        }
        // FL's note repeat: the hit repeats every `repeat` of a step until the next hit (at most a beat)
        let every = ((TICKS_PER_STEP as f64 * h.repeat).round() as i64).max(1);
        let stop = next.min(h.start + 4 * TICKS_PER_STEP);
        let mut t = h.start;
        while t < stop {
            add(t, every.min(stop - t));
            t += every;
        }
    }
    notes
}

// ---------------------------------------------------------------------------------------------------------------------
// The local sample library
// ---------------------------------------------------------------------------------------------------------------------

fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut w = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            w.push(c.to_ascii_lowercase());
        } else if !w.is_empty() {
            out.push(std::mem::take(&mut w));
        }
    }
    if !w.is_empty() {
        out.push(w);
    }
    // "Kick01" / "Snare_3" -> also the letters without the digits
    let extra: Vec<String> = out
        .iter()
        .filter_map(|x| {
            let letters: String = x.chars().filter(|c| !c.is_ascii_digit()).collect();
            (!letters.is_empty() && letters != *x).then_some(letters)
        })
        .collect();
    out.extend(extra);
    out
}

fn has_any(w: &[String], keys: &[&str]) -> bool {
    keys.iter().any(|k| w.iter().any(|x| x == k))
}

fn category_of_words(w: &[String]) -> String {
    let hat = has_any(w, &["hat", "hats", "hihat", "hihats", "hh", "hi", "chat", "ohat", "phat"]);
    if has_any(w, &["ghost"]) && has_any(w, &["snare", "snr", "sd"]) {
        return "ghost snare".to_string();
    }
    // a drum kit's microphones ("tom1_oh", "kick room") name the drum first: "oh" / "ch" alone are weak words
    let other_drum = has_any(w, &["kick", "snare", "tom", "toms", "clap", "rim", "ride", "crash", "cymbal", "perc"]);
    if (hat && has_any(w, &["open", "oh", "ohat"]))
        || has_any(w, &["ohh", "ophat", "openhat", "ohat"])
        || (!other_drum && has_any(w, &["oh"]))
    {
        return "open hat".to_string();
    }
    if hat || has_any(w, &["chh", "clhat", "closedhat", "pedal"]) || (!other_drum && has_any(w, &["ch"])) {
        return "closed hat".to_string();
    }
    if has_any(w, &["ride"]) {
        return "ride".to_string();
    }
    if has_any(w, &["crash", "splash", "china", "cymbal", "cymbals", "cym"]) {
        return "crash".to_string();
    }
    if has_any(w, &["rim", "rims", "rimshot", "sidestick", "stick"]) {
        return "rim".to_string();
    }
    if has_any(w, &["clap", "claps", "clp"]) {
        return "clap".to_string();
    }
    if has_any(w, &["snare", "snares", "snr", "sd"]) {
        return "snare".to_string();
    }
    if has_any(w, &["sub"]) || (has_any(w, &["808"]) && has_any(w, &["bass", "boom"])) {
        return "sub kick".to_string();
    }
    if has_any(w, &["kick", "kicks", "kik", "bd", "bassdrum"]) {
        return "kick".to_string();
    }
    if has_any(w, &["shaker", "shakers", "shk", "tamb", "tambourine", "maraca", "maracas"]) {
        return "shaker".to_string();
    }
    if has_any(w, &["tom", "toms"]) {
        return "tom".to_string();
    }
    if has_any(w, &["conga", "congas", "bongo", "bongos", "djembe", "tabla", "timbale", "timbales", "cajon"]) {
        return "hand drums".to_string();
    }
    if has_any(w, &["cowbell"]) || (has_any(w, &["cow"]) && has_any(w, &["bell"])) {
        return "cowbell".to_string();
    }
    if has_any(
        w,
        &[
            "perc", "percs", "percussion", "clav", "claves", "block", "woodblock", "guiro", "triangle", "cabasa", "agogo",
            "snap", "snaps",
        ],
    ) {
        return "percussion".to_string();
    }
    String::new()
}

/// The one-shot category of a sample from its path (folders + name), "" = not a drum one-shot.
pub fn classify_sample(path: &str) -> String {
    let p = path.replace('\\', "/");
    let slash = p.rfind('/');
    let mut file = slash.map_or(p.as_str(), |s| &p[s + 1..]);
    let dot = file.rfind('.');
    let ext = dot.map_or(String::new(), |d| file[d + 1..].to_ascii_lowercase());
    const AUDIO: [&str; 7] = ["wav", "wv", "flac", "ogg", "mp3", "aif", "aiff"];
    if !AUDIO.contains(&ext.as_str()) {
        return String::new();
    }
    if let Some(d) = dot {
        file = &file[..d];
    }

    let folder_part = slash.map_or("", |s| &p[..s]);
    let folders = words(folder_part);
    let name = words(file);
    // loops, construction kits, vocals and effects are not one-shots
    if has_any(&name, &["loop", "loops", "bpm", "fill", "roll", "break", "breaks"])
        || has_any(&folders, &["loops", "vocals", "instruments", "risers", "flex", "shapes", "sfx", "fx", "foley"])
    {
        return String::new();
    }
    // multi-microphone kits: the room / overhead mics and the extra round robins are not one-shots
    if has_any(&folders, &["kits", "kit"])
        && has_any(&name, &["oh", "room", "rooms", "overhead", "overheads", "amb", "bleed", "rr2", "rr3", "rr4", "rr5", "rr6", "rr7", "rr8"])
    {
        return String::new();
    }

    let c = category_of_words(&name);
    if !c.is_empty() {
        return c;
    }
    // the folder (FL's packs: Drums/Kicks, Drums (ModeAudio)/Hi Hats...); the last one that says something
    for part in folder_part.split('/').rev() {
        let c = category_of_words(&words(part));
        if !c.is_empty() {
            return c;
        }
    }
    String::new()
}

/// Categories a slot / channel can fall back on when the library has none of its own.
pub fn fallback_categories(c: &str) -> Vec<String> {
    let list: &[&str] = match c {
        "ghost snare" => &["snare", "rim", "clap"],
        "sub kick" => &["kick"],
        "rim" => &["snare", "percussion"],
        "clap" => &["snare"],
        "snare" => &["clap"],
        "extra hat" => &["closed hat"],
        "open hat" => &["closed hat"],
        "shaker" => &["percussion", "closed hat"],
        "hand drums" | "cowbell" | "tom" => &["percussion"],
        "percussion" => &["shaker", "hand drums", "rim"],
        "ride" | "crash" | "cymbals" => &["crash", "ride", "open hat"],
        _ => &[],
    };
    list.iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub by_category: BTreeMap<String, Vec<String>>,
}

impl Library {
    pub fn add(&mut self, path: &str) {
        let c = classify_sample(path);
        if !c.is_empty() {
            self.by_category.entry(c).or_default().push(path.to_string());
        }
    }
    pub fn is_empty(&self) -> bool {
        self.by_category.is_empty()
    }
    pub fn size(&self) -> usize {
        self.by_category.values().map(Vec::len).sum()
    }
}

/// The built-in LYNX drum for a category (no sample library).
pub fn builtin_drum_for(c: &str) -> InstrumentKind {
    match c {
        "kick" | "sub kick" => InstrumentKind::Kick,
        "snare" | "ghost snare" | "rim" => InstrumentKind::Snare,
        "clap" => InstrumentKind::Clap,
        _ => InstrumentKind::Hat,
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelPlan {
    /// "Kit 1"
    pub slot: String,
    /// "snare"
    pub category: String,
    /// "" = built-in drum
    pub sample_path: String,
    /// set_blanks: a slot left without steps
    pub blank: bool,
    /// channel index 0, rebased by apply()
    pub notes: Vec<Note>,
    pub bars: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub genre: String,
    pub bpm: f64,
    pub swing: f32,
    pub bars: i32,
    pub channels: Vec<ChannelPlan>,
}

#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub config: Option<Config>,
    /// presets per genre id (FL's file, else LYNX's own); filled by the caller
    pub presets: BTreeMap<String, Vec<Preset>>,
    pub library: Option<Library>,
}

/// A picked sample and the category it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SamplePick {
    pub path: String,
    pub category: String,
}

/// `update_pattern_tempo` (randomise): an integer in the genre's range.
pub fn pick_tempo(g: &Genre, rng: &mut FlRand) -> f64 {
    let width = g.tempo_max - g.tempo_min;
    if width <= 0.0 {
        return g.default_tempo;
    }
    let mode = ((g.default_tempo - g.tempo_min) / width).clamp(0.0, 1.0);
    (rng.triangular(mode, 2) * width) as i32 as f64 + g.tempo_min
}

/// The tempo a genre suggests, as a whole number.
pub fn suggested_tempo(genre: &Genre) -> i32 {
    genre.default_tempo.round() as i32
}

/// The same number, looking the genre up like [`generate`] does.
pub fn suggested_tempo_of(sources: &Sources, genre_id: &str) -> i32 {
    let own = builtin_config();
    let genre = sources
        .config
        .as_ref()
        .and_then(|c| c.find(genre_id))
        .or_else(|| own.find(genre_id))
        .or_else(|| own.find(&own.default_genre))
        .expect("the built-in configuration has a default genre");
    suggested_tempo(genre)
}

/// Picks a sample of the category (or of its fallbacks), avoiding `recent`; `None` = none in the library.
pub fn pick_sample(library: &Library, category: &str, rng: &mut FlRand, recent: &[String]) -> Option<SamplePick> {
    let mut order = vec![category.to_string()];
    order.extend(fallback_categories(category));
    for c in order {
        let Some(list) = library.by_category.get(&c).filter(|v| !v.is_empty()) else {
            continue;
        };
        let mut pool: Vec<&String> = list.iter().filter(|s| !recent.contains(s)).collect();
        if pool.is_empty() {
            pool = list.iter().collect();
        }
        let path = pool[rng.next_int() as usize % pool.len()].clone();
        return Some(SamplePick { path, category: c });
    }
    None
}

/// The steps of one channel: a preset of the genre with a lane for the category (weighted), its notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    pub notes: Vec<Note>,
    pub bars: i32,
    pub preset: String,
}

fn collect_lanes<'a>(
    presets: &'a [Preset],
    category: &str,
    candidates: &mut Vec<(&'a Preset, &'a Lane)>,
    weights: &mut Vec<f64>,
) {
    for p in presets {
        if let Some(lane) = p.lane_for(category) {
            candidates.push((p, lane));
            weights.push(p.weight.max(0.0));
        }
    }
}

pub fn generate_steps(sources: &Sources, genre_id: &str, category: &str, rng: &mut FlRand) -> Steps {
    let mut candidates: Vec<(&Preset, &Lane)> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    let own;

    let mut presets: &[Preset] = sources.presets.get(genre_id).map_or(&[], Vec::as_slice);
    collect_lanes(presets, category, &mut candidates, &mut weights);
    for f in fallback_categories(category) {
        if candidates.is_empty() {
            collect_lanes(presets, &f, &mut candidates, &mut weights);
        }
    }
    if candidates.is_empty() {
        own = builtin_presets(genre_id);
        presets = &own;
        collect_lanes(presets, category, &mut candidates, &mut weights);
        for f in fallback_categories(category) {
            if candidates.is_empty() {
                collect_lanes(presets, &f, &mut candidates, &mut weights);
            }
        }
    }
    if candidates.is_empty() {
        return Steps { notes: Vec::new(), bars: 1, preset: String::new() };
    }

    // util.get_random_preset_name: u * sum(weights), the first preset whose running sum passes it
    let total: f64 = weights.iter().sum();
    let target = rng.uniform() * total;
    let mut pick = candidates.len() - 1;
    let mut run = 0.0;
    for (i, w) in weights.iter().enumerate() {
        run += w;
        if run > target {
            pick = i;
            break;
        }
    }
    let (preset, lane) = candidates[pick];
    let bars = LOOP_BARS;
    Steps { notes: lane_notes(lane, bars, 0, 60), bars, preset: preset.name.clone() }
}

/// DrumKit.set_blanks: marks up to 2 slots blank (odds (1 - kit weight) * 0.3, lightest first); >= 2 stay.
pub fn set_blanks(genre: &Genre, channels: &mut [ChannelPlan], rng: &mut FlRand, locked: &[bool]) {
    const MAX_BLANK: i32 = 2;
    const MIN_NON_BLANK: i32 = 2;
    const BLANK_CHANCE_MULT: f64 = 0.3;
    if (channels.len() as i32) < genre.size_min {
        return;
    }
    let mut order: Vec<(usize, f64)> = Vec::new();
    for (i, c) in channels.iter().enumerate() {
        let w = genre.kit_weight(&c.category);
        if w >= 0.0 && !locked.get(i).copied().unwrap_or(false) {
            order.push((i, w));
        }
    }
    order.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut blanks = 0;
    let mut non_blank = order.len() as i32;
    for (index, weight) in order {
        if blanks >= MAX_BLANK || non_blank <= MIN_NON_BLANK {
            return;
        }
        if rng.uniform() < (1.0 - weight) * BLANK_CHANCE_MULT {
            channels[index].blank = true;
            channels[index].notes.clear();
            blanks += 1;
            non_blank -= 1;
        }
    }
}

pub fn generate(sources: &Sources, genre_id: &str, seed: u64) -> Plan {
    let mut rng = FlRand::new(seed);
    let own = builtin_config();
    let genre = sources
        .config
        .as_ref()
        .and_then(|c| c.find(genre_id))
        .or_else(|| own.find(genre_id))
        .or_else(|| own.find(&own.default_genre))
        .expect("the built-in configuration has a default genre");
    let mut plan = Plan {
        genre: genre.id.clone(),
        bpm: pick_tempo(genre, &mut rng),
        swing: genre.default_swing.clamp(0.0, 1.0) as f32,
        bars: 1,
        channels: Vec::new(),
    };
    let none = Library::default();
    let library = sources.library.as_ref().unwrap_or(&none);
    for slot in &genre.kit_slots {
        let mut c = ChannelPlan {
            slot: slot.label.clone(),
            category: slot.options.first().cloned().unwrap_or_else(|| "kick".to_string()),
            ..Default::default()
        };
        c.bars = 1;
        // the slot's sample: one of its categories (the channel then plays the category of the sample it got)
        if !library.is_empty() {
            let mut options = slot.options.clone();
            rng.shuffle(&mut options);
            // a category the library has samples of first, then one that falls back on a related category
            options.sort_by_key(|o| !library.by_category.get(o).is_some_and(|v| !v.is_empty()));
            for o in options {
                if let Some(s) = pick_sample(library, &o, &mut rng, &[]) {
                    c.sample_path = s.path;
                    c.category = o;
                    break;
                }
            }
        }
        let steps = generate_steps(sources, &genre.id, &c.category, &mut rng);
        c.notes = steps.notes;
        c.bars = steps.bars;
        plan.bars = plan.bars.max(c.bars);
        plan.channels.push(c);
    }
    set_blanks(genre, &mut plan.channels, &mut rng, &[]);
    plan
}

// ---------------------------------------------------------------------------------------------------------------------
// Applying it to a song
// ---------------------------------------------------------------------------------------------------------------------

/// "Loop Starter #N", N the first number no pattern uses.
pub fn next_pattern_name(song: &Song) -> String {
    let mut n = 1;
    loop {
        let name = format!("Loop Starter #{n}");
        if !song.patterns.iter().any(|p| p.name == name) {
            return name;
        }
        n += 1;
    }
}

fn display_name(category: &str) -> String {
    let mut s = category.to_string();
    if let Some(first) = s.chars().next() {
        s.replace_range(0..first.len_utf8(), &first.to_uppercase().to_string());
    }
    s
}

fn steps_insert(song: &mut Song) -> i32 {
    // FL names the Loop Starter steps' mixer track "LS Steps"
    for i in 1..song.mixer.size() {
        if song.mixer[i].name == "LS Steps" {
            return i as i32;
        }
    }
    let t = song.claim_free_insert();
    if t > 0 {
        song.mixer[t as usize].name = "LS Steps".to_string();
    }
    t
}

/// New pattern + channels (one shared insert "LS Steps"); returns the pattern index.
pub fn apply(song: &mut Song, plan: &Plan) -> i32 {
    let pattern = Pattern {
        name: next_pattern_name(song),
        loop_starter_genre: plan.genre.clone(),
        length_ticks: plan.bars.max(1) as i64 * 16 * TICKS_PER_STEP,
        ..Default::default()
    };
    song.patterns.push(pattern);
    let pattern_index = song.patterns.len() as i32 - 1;
    let insert = steps_insert(song);

    let mut notes: Vec<Note> = Vec::new();
    for c in &plan.channels {
        let mut def = ChannelDef { name: display_name(&c.category), ..Default::default() };
        if !c.sample_path.is_empty() {
            def.instrument = InstrumentKind::Sampler;
            def.sample_path = c.sample_path.clone();
        } else {
            def.instrument = builtin_drum_for(&c.category);
        }
        def.mixer_track = insert;
        def.loop_starter_pattern = pattern_index;
        def.loop_starter_slot = c.slot.clone();
        def.loop_starter_category = c.category.clone();
        song.channels.push(def);
        let ch = song.channels.size() as i32 - 1;
        for n in &c.notes {
            notes.push(Note { channel: ch, ..n.clone() });
        }
    }
    let p = &mut song.patterns[pattern_index as usize];
    for n in notes {
        p.notes.push(n);
    }
    p.sort_notes();
    song.bpm = plan.bpm;
    song.swing = plan.swing;
    song.current_pattern = pattern_index;
    pattern_index
}

/// The Simple workflow's starter beats: the plan's kit as plain channels (one per row, in the plan's order).
pub fn kit_channels(plan: &Plan) -> Vec<ChannelDef> {
    plan.channels
        .iter()
        .map(|c| {
            let mut def = ChannelDef { name: display_name(&c.category), ..Default::default() };
            if !c.sample_path.is_empty() {
                def.instrument = InstrumentKind::Sampler;
                def.sample_path = c.sample_path.clone();
            } else {
                def.instrument = builtin_drum_for(&c.category);
            }
            def
        })
        .collect()
}

/// The plan's steps as one pattern whose notes' channel is the row.
pub fn kit_pattern(plan: &Plan) -> Pattern {
    let mut p = Pattern { length_ticks: plan.bars.max(1) as i64 * 16 * TICKS_PER_STEP, ..Default::default() };
    for (row, c) in plan.channels.iter().enumerate() {
        for n in &c.notes {
            p.notes.push(Note { channel: row as i32, ..n.clone() });
        }
    }
    p.sort_notes();
    p
}

/// The Loop Starter channels of a pattern.
pub fn channels_of(song: &Song, pattern: i32) -> Vec<i32> {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return Vec::new();
    }
    song.channels
        .iter()
        .enumerate()
        .filter(|(_, c)| c.loop_starter_pattern == pattern)
        .map(|(i, _)| i as i32)
        .collect()
}

/// New steps for one channel: replaces only its notes.
pub fn set_channel_notes(song: &mut Song, pattern: i32, channel: i32, notes: &[Note], bars: i32) {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return;
    }
    let p = &mut song.patterns[pattern as usize];
    p.notes.edit().retain(|n| n.channel != channel);
    for n in notes {
        p.notes.push(Note { channel, ..n.clone() });
    }
    p.sort_notes();
    let ticks = bars.max(1) as i64 * 16 * TICKS_PER_STEP;
    if p.length_ticks > 0 && p.length_ticks < ticks {
        p.length_ticks = ticks;
    }
}

/// Send to Playlist: the pattern at `at` on the first track with no clip from there to its end;
/// the channels leave Loop Starter. Returns the track, -1 if no track is free.
pub fn send_to_playlist(song: &mut Song, pattern: i32, at: i64) -> i32 {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return -1;
    }
    let length = TICKS_PER_STEP.max(song.patterns[pattern as usize].effective_length(song.meter()));
    let at = at.max(0);
    const MAX_TRACKS: i32 = 500;
    let mut track = -1;
    for t in 0..MAX_TRACKS {
        let used = song
            .playlist
            .iter()
            .any(|c| c.track == t && c.start < at + length && c.start + c.length > at);
        if !used {
            track = t;
            break;
        }
    }
    if track < 0 {
        return -1;
    }
    song.playlist.push(Clip { pattern, track, start: at, length, ..Default::default() });
    // the channels leave Loop Starter
    for c in song.channels.edit() {
        if c.loop_starter_pattern == pattern {
            c.loop_starter_pattern = -1;
        }
    }
    song.patterns[pattern as usize].loop_starter_genre.clear();
    track
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::MixerTrack;

    #[test]
    fn fl_random_bit_exact() {
        // reference values from FL's own toolbox.py run in Python 3.12
        let mut r = FlRand::new(12345);
        for e in [556608163u32, 323275282, 1178251266, 1799102494, 2023681743] {
            assert_eq!(r.next_int(), e);
        }
        let mut big = FlRand::new(17300000000000000);
        assert_eq!(big.next_int(), 1545453568);
        let mut u = FlRand::new(7);
        assert!((u.uniform() - 0.6524758473969996).abs() < 1e-15);
        assert!((u.uniform() - 0.806957297027111).abs() < 1e-15);
        let mut t = FlRand::new(99);
        assert!((t.triangular(0.4545, 2) - 0.43193142499968346).abs() < 1e-12);
        assert!((t.triangular(0.4545, 2) - 0.5472468796865708).abs() < 1e-12);
    }

    #[test]
    fn step_tokens() {
        // drum_setup.py: velocity range(72, 125, 4) / 128 (default state 7), shift a..x / 24, octave q r s, offset 0..b
        assert!((velocity_of_token('0') - 72.0 / 128.0).abs() < 1e-6);
        assert!((velocity_of_token('d') - 124.0 / 128.0).abs() < 1e-6);
        assert!((velocity_of_token('`') - 100.0 / 128.0).abs() < 1e-6);
        assert_eq!(shift_of_token('a'), 0.0);
        assert!((shift_of_token('m') - 0.5).abs() < 1e-12);
        assert_eq!(shift_of_token('`'), 0.0);
        assert_eq!(octave_of_token('q'), -1);
        assert_eq!(octave_of_token('r'), 0);
        assert_eq!(octave_of_token('s'), 1);
        assert_eq!(semitone_of_token('7'), 7);
        assert_eq!(semitone_of_token('b'), 11);
        assert_eq!(semitone_of_token('`'), 0);
        assert_eq!(repeat_proportion_of_token('0'), 1.0);
        assert_eq!(repeat_proportion_of_token('3'), 0.5);
        assert!((repeat_proportion_of_token('7') - 1.0 / 6.0).abs() < 1e-12);
        assert_eq!(preset_file_name("trap"), "trap presets.lstj");
    }

    #[test]
    fn presets_and_notes() {
        let text = r#"{"P1": {"genre": "trap", "weight": 2, "kit": ["kick", "ghost snare|clap"],
            "rhythm_strs": [">```>```>```>```", "````>```````>```"], "vel_strs": ["dddddddddddddddd", "0000000000000000"],
            "repeat_strs": ["0000000000000000", "0000300000000000"],
            "refs": {"kick": {"rhythm": [">```````````````", ">```>```````````"]}}}}"#;
        let presets = parse_presets(text);
        assert_eq!(presets.len(), 1);
        let p = &presets[0];
        assert_eq!((p.name.as_str(), p.genre.as_str(), p.weight, p.lanes.len()), ("P1", "trap", 2.0, 2));
        assert_eq!(p.lanes[1].kit, ["ghost snare", "clap"]);
        assert_eq!(p.lane_for("clap"), Some(&p.lanes[1]));
        assert_eq!(p.lane_for("ride"), None);
        // the kick: 4 bars alternate its two variants (1 hit, 2 hits)
        let kick = lane_notes(&p.lanes[0], 4, 3, 60);
        assert_eq!(kick.len(), 6);
        assert_eq!((kick[0].start, kick[1].start, kick[2].start), (0, 16 * TICKS_PER_STEP, 20 * TICKS_PER_STEP));
        assert_eq!((kick[0].channel, kick[0].key), (3, 60));
        assert!(kick[0].length <= TICKS_PER_STEP);
        // the snare's repeat '3' (every half step) fills up to the next hit, at most a beat
        let snare = lane_notes(&p.lanes[1], 1, 0, 60);
        assert_eq!(snare.len(), 8 + 1);
        assert_eq!(snare[1].start - snare[0].start, TICKS_PER_STEP / 2);
    }

    #[test]
    fn config() {
        let text = r#"{"default_genre": "trap", "same_sample_block_count": {"oneshot": 3},
          "tag_map": {"trap": {"label": "Trap"}, "lofi": {"label": "Lo-Fi"}},
          "genres": {
            "trap": {"weight": 1, "kit": {"kick": 1, "snare": 0.5}, "size": [3, 6], "default_tempo": 140, "tempo_range": [130, 152],
                     "content": ["loops", "oneshots"],
                     "templates": [{"host": "FLS", "channels": [{"tool": "Audio", "label": "Drums"}, {"tool": "Drum", "label": "Kit 1"}, {"tool": "Drum", "label": "Kit 2"}]}],
                     "oneshot_channels": {"Kit 1": {"options": ["kick"]}, "Kit 2": {"options": ["snare", "clap"]}}},
            "lofi": {"content": ["Raw"]}}}"#;
        let c = parse_config(text).expect("a configuration");
        assert!(c.from_fl);
        assert_eq!((c.default_genre.as_str(), c.genres.len()), ("trap", 2));
        let trap = c.find("trap").unwrap();
        assert_eq!((trap.label.as_str(), trap.tempo_min, trap.tempo_max), ("Trap", 130.0, 152.0));
        assert_eq!(trap.kit_slots.len(), 2);
        assert_eq!((trap.kit_slots[1].label.as_str(), trap.kit_slots[1].options.len()), ("Kit 2", 2));
        // FL lists only the genres with loops / one-shots content
        assert_eq!(c.listed().len(), 1);
        assert!(parse_config("[1, 2]").is_none());
        // update_pattern_tempo: an integer in the range
        let mut rng = FlRand::new(5);
        for _ in 0..50 {
            let bpm = pick_tempo(trap, &mut rng);
            assert!(bpm >= 130.0 && bpm < 152.0);
            assert_eq!(bpm, bpm.floor());
        }
        let own = builtin_config();
        assert!(own.find(&own.default_genre).is_some());
    }

    fn base_channels() -> Vec<ChannelPlan> {
        ["kick", "snare", "rim", "shaker", "tom"]
            .iter()
            .map(|c| ChannelPlan { category: c.to_string(), notes: vec![Note::default(); 2], ..Default::default() })
            .collect()
    }

    #[test]
    fn set_blanks_keeps_the_kit() {
        let g = Genre {
            kit: vec![
                ("kick".into(), 1.0),
                ("snare".into(), 1.0),
                ("rim".into(), 0.0),
                ("shaker".into(), 0.0),
                ("tom".into(), 0.0),
            ],
            size_min: 3,
            ..Default::default()
        };
        let base = base_channels();
        for seed in 1..200u64 {
            let mut chans = base.clone();
            let mut rng = FlRand::new(seed);
            set_blanks(&g, &mut chans, &mut rng, &[]);
            let blanks = chans.iter().filter(|c| c.blank).count();
            assert!(blanks <= 2); // DRUMS_MAX_BLANK
            assert!(!chans[0].blank && !chans[1].blank); // weight 1: never blank
        }
        // below the kit's minimum size nothing is blank; locked slots are never blank
        let mut two = base[..2].to_vec();
        let mut rng = FlRand::new(3);
        set_blanks(&g, &mut two, &mut rng, &[]);
        assert!(!two[0].blank && !two[1].blank);
        for seed in 1..100u64 {
            let mut chans = base.clone();
            let mut r = FlRand::new(seed);
            set_blanks(&g, &mut chans, &mut r, &[false, false, true, true, true]);
            assert!(chans.iter().all(|c| !c.blank));
        }
    }

    #[test]
    fn classifier() {
        assert_eq!(classify_sample("Packs/Drums/Kicks/Big Kick.wav"), "kick");
        assert_eq!(classify_sample("Packs/Drums/Hats/707 OH.wav"), "open hat");
        assert_eq!(classify_sample("Packs/Legacy/Collider Sub Kick.wav"), "sub kick");
        assert_eq!(classify_sample("Packs/Kit/tom1_oh.wav"), ""); // a kit's overhead mic, not a one-shot
        assert_eq!(classify_sample("Packs/Loops/Drum Loop 120 bpm.wav"), "");
        let mut lib = Library::default();
        lib.add("a/Kick 1.wav");
        lib.add("a/Kick 2.wav");
        lib.add("a/Loop 90bpm.wav");
        assert_eq!(lib.size(), 2);
        let mut rng = FlRand::new(1);
        // a re-roll avoids the recent samples
        let recent = vec!["a/Kick 1.wav".to_string()];
        for _ in 0..20 {
            assert_eq!(pick_sample(&lib, "kick", &mut rng, &recent).unwrap().path, "a/Kick 2.wav");
        }
        assert!(pick_sample(&lib, "ride", &mut rng, &[]).is_none() || !fallback_categories("ride").is_empty());
    }

    #[test]
    fn generate_apply_send() {
        let config = builtin_config();
        let src = Sources { config: Some(config), ..Default::default() };
        let a = generate(&src, "trap", 42);
        let b = generate(&src, "trap", 42);
        assert_eq!((a.genre.as_str(), a.channels.len(), a.bars), ("trap", 6, LOOP_BARS));
        assert_eq!((a.bpm, a.channels.len()), (b.bpm, b.channels.len())); // same seed, same loop
        assert!(a.bpm >= 135.0 && a.bpm < 146.0);
        let with_notes = a.channels.iter().filter(|c| !c.notes.is_empty()).count();
        assert!(with_notes >= 2);

        let mut song = Song::default();
        song.mixer = vec![MixerTrack::default(); 5].into(); // master + 4 inserts
        let patterns_before = song.patterns.len() as i32;
        let channels_before = song.channels.size() as i32;
        let p = apply(&mut song, &a);
        assert_eq!(p, patterns_before);
        assert_eq!(song.current_pattern, p);
        assert_eq!(song.patterns[p as usize].name, "Loop Starter #1");
        assert_eq!(song.patterns[p as usize].loop_starter_genre, "trap");
        assert_eq!(next_pattern_name(&song), "Loop Starter #2");
        let chans = channels_of(&song, p);
        assert_eq!(chans.len(), 6);
        assert_eq!(chans[0], channels_before);
        assert_eq!(song.bpm, a.bpm);
        let insert = song.channels[chans[0] as usize].mixer_track;
        assert!(insert > 0 && song.mixer[insert as usize].name == "LS Steps");
        assert!(song.patterns[p as usize].notes.iter().all(|n| n.channel >= channels_before));
        // a second loop shares the "LS Steps" insert
        let p2 = apply(&mut song, &generate(&src, "house", 7));
        assert_eq!(song.channels[channels_of(&song, p2)[0] as usize].mixer_track, insert);

        // new steps for one channel replace only its notes
        let ch = chans[0];
        set_channel_notes(&mut song, p, ch, &[], 4);
        assert!(song.patterns[p as usize].notes.iter().all(|n| n.channel != ch));

        // send to playlist: first free track at the position; the channels leave Loop Starter
        let blocker = Clip { track: 0, start: 0, length: 1_000_000, pattern: p2, ..Default::default() };
        song.playlist.push(blocker);
        let t = send_to_playlist(&mut song, p, 0);
        assert_eq!(t, 1);
        assert_eq!(song.playlist[song.playlist.size() - 1].pattern, p);
        assert_eq!(song.playlist[song.playlist.size() - 1].track, 1);
        assert!(channels_of(&song, p).is_empty());
        assert!(!channels_of(&song, p2).is_empty());

        // removing a pattern keeps the other loop's channels pointing at it
        song.remove_pattern(p);
        assert!(!channels_of(&song, p2 - 1).is_empty());
    }

    #[test]
    fn config_json_edges() {
        // a BOM, JSONC comments and a default genre that is not there (the first genre)
        let text = "\u{feff}{ // line\n \"default_genre\": \"missing\",\n /* block */ \"genres\": {\"x\": \
                    {\"weight\": 2, \"size\": [3], \"tempo_range\": [100]}}}";
        let c = parse_config(text).expect("a configuration");
        assert!(c.from_fl);
        assert_eq!(c.default_genre, "x");
        let g = c.find("x").expect("the genre");
        assert_eq!(g.weight, 2.0);
        assert_eq!((g.size_min, g.size_max), (3, 0)); // a one-item size: only the first
        assert_eq!((g.tempo_min, g.tempo_max), (0.0, 0.0)); // a one-item range is ignored
        assert_eq!(g.default_tempo, 120.0);
        assert_eq!((g.label.as_str(), g.has_content), ("x", false));
        assert!(c.listed().is_empty());
        // a non-object genre is skipped; the block count reads its number
        let c = parse_config(r#"{"genres": {"x": 1, "y": {}}, "same_sample_block_count": {"oneshot": 5}}"#).unwrap();
        assert_eq!(c.genres.len(), 1);
        assert_eq!((c.default_genre.as_str(), c.same_sample_block_count), ("y", 5));
        // string escapes: a Latin-1 escape and a surrogate pair
        let c = parse_config(r#"{"genres": {"x": {}}, "tag_map": {"x": {"label": "A\u00e9\n\uD834\uDD1E"}}}"#).unwrap();
        assert_eq!(c.find("x").unwrap().label, "A\u{e9}\n\u{1d11e}");
        // malformed JSON is not a configuration
        for bad in [
            "{\"genres\": {\"x\": {}}} trailing",
            "{\"genres\": {\"x\": {}},}",
            "{\"genres\": {\"x\": {\"weight\": 01}}}",
            "{\"genres\": {\"x\": {}} /* open",
            "{\"genres\": {\"x\": {\"label\": \"\\q\"}}}",
            "{\"genres\": {\"x\": {\"label\": \"open}}}",
            "{}",
            "{\"genres\": []}",
            "{\"genres\": {}}",
        ] {
            assert!(parse_config(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn preset_and_lane_edges() {
        assert!(parse_presets("").is_empty());
        assert!(parse_presets("[1, 2]").is_empty());
        let presets = parse_presets(
            r#"{"A": 1,
                "B": {"kit": ["kick"], "rhythm_strs": [""]},
                "C": {"kit": ["kick", 5], "rhythm_strs": [">"], "shift_strs": ["m"], "repeat_strs": ["3"],
                      "refs": {"kick": {"rhythm": ["", ">"], "oct": ["q", "s"]}}}}"#,
        );
        assert_eq!(presets.len(), 2); // A has no object; B and C have lanes
        assert_eq!((presets[0].name.as_str(), presets[0].weight), ("B", 1.0));
        assert!(lane_notes(&presets[0].lanes[0], 4, 0, 60).is_empty()); // an empty rhythm has no steps
        let lanes = &presets[1].lanes;
        assert_eq!(lanes.len(), 1); // the non-string kit entry is ""
        assert_eq!(lanes[0].bars.len(), 2);
        assert_eq!(lanes[0].bars[0], lanes[0].main); // an empty bar rhythm: the main one
        let notes = lane_notes(&lanes[0], 2, 3, 60);
        assert_eq!((notes[0].start, notes[0].channel), (TICKS_PER_STEP / 2, 3));
        assert!(notes.iter().any(|n| n.key == 72), "{notes:?}"); // the second bar's octave

        // no bars: one; a bar string of the wrong length falls back to the main bar
        let lane = Lane {
            main: LaneBar { shift: "m".into(), note: "7".into(), oct: "s".into(), vel: "d".into(), ..Default::default() },
            bars: vec![LaneBar { rhythm: ">".into(), shift: "ab".into(), ..Default::default() }],
            ..Default::default()
        };
        let notes = lane_notes(&lane, 0, 0, 60);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].start, TICKS_PER_STEP / 2);
        assert_eq!(notes[0].key, 60 + 12 + 7);
        assert!((notes[0].velocity - 124.0 / 128.0).abs() < 1e-6);
        assert_eq!(notes[0].length, TICKS_PER_STEP / 2); // no repeat: up to the bar's end
        // the key stays in 0..127
        let high = Lane { main: LaneBar { rhythm: ">".into(), oct: "s".into(), note: "b".into(), ..Default::default() }, ..Default::default() };
        assert_eq!(lane_notes(&high, 1, 0, 127)[0].key, 127);
    }

    #[test]
    fn library_pick_and_tempo_edges() {
        assert_eq!(classify_sample(""), "");
        assert_eq!(classify_sample("a.WAV"), ""); // audio, but no drum word
        assert_eq!(classify_sample("Packs\\Drums\\Kicks\\Big KICK.WAV"), "kick");
        assert_eq!(classify_sample("Packs\\Drums\\Hats\\Hat.wav"), "closed hat");
        assert_eq!(classify_sample("Packs\\Loops\\Kick.wav"), ""); // a loops folder has no one-shots
        let mut library = Library::default();
        assert!(library.is_empty());
        library.add("a/Kick 1.wav");
        library.add("a/Kick 1.wav");
        assert_eq!(library.size(), 2); // every file is kept
        let mut rng = FlRand::new(1);
        assert!(pick_sample(&Library::default(), "kick", &mut rng, &[]).is_none());
        assert_eq!(pick_sample(&library, "kick", &mut rng, &[]).unwrap().category, "kick");
        // a category with no sample falls back on a related one
        let mut snares = Library::default();
        snares.add("a/Snare.wav");
        assert_eq!(pick_sample(&snares, "clap", &mut rng, &[]).unwrap().category, "snare");
        // every sample recent: the whole list is used again
        assert!(pick_sample(&snares, "snare", &mut rng, &["a/Snare.wav".to_string()]).is_some());
        // a tempo range with no width keeps the default
        let g = Genre { default_tempo: 123.0, tempo_min: 120.0, tempo_max: 120.0, ..Default::default() };
        assert_eq!(pick_tempo(&g, &mut rng), 123.0);
        assert_eq!(suggested_tempo(&g), 123);
    }

    #[test]
    fn generate_falls_back_and_clamps() {
        // an unknown genre uses the built-in default, and its swing is clamped
        let config = Config {
            default_genre: "x".into(),
            genres: vec![Genre {
                id: "x".into(),
                tempo_min: 100.0,
                tempo_max: 100.0,
                default_tempo: 123.0,
                default_swing: 2.0,
                kit_slots: vec![KitSlot { label: "Kit 1".into(), options: Vec::new() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let sources = Sources { config: Some(config), ..Default::default() };
        let plan = generate(&sources, "unknown", 1);
        assert_eq!(plan.genre, "edm"); // not the config's default genre
        assert_eq!(plan.swing, 0.0); // the built-in genre's swing
        assert!(plan.bpm >= 122.0 && plan.bpm < 128.0);
        assert_eq!(suggested_tempo_of(&sources, "unknown"), 126);
        // a known genre with a zero-width tempo range keeps its default, and its swing is clamped
        let plan = generate(&sources, "x", 1);
        assert_eq!(plan.genre, "x");
        assert_eq!(plan.bpm, 123.0);
        assert_eq!(plan.swing, 1.0);
        assert_eq!(plan.channels.len(), 1);
        assert_eq!(plan.channels[0].category, "kick"); // no options: the first mode

        // a preset with no lane for the category uses its fallback category
        let presets = BTreeMap::from([(
            "trap".to_string(),
            vec![Preset {
                name: "P".into(),
                weight: 1.0,
                lanes: vec![Lane {
                    kit: vec!["snare".into()],
                    main: LaneBar { rhythm: ">".into(), ..Default::default() },
                    bars: Vec::new(),
                }],
                ..Default::default()
            }],
        )]);
        let sources = Sources { presets, ..Default::default() };
        let steps = generate_steps(&sources, "trap", "clap", &mut FlRand::new(1)); // clap falls back on snare
        assert_eq!(steps.preset, "P");
        assert!(!steps.notes.is_empty());
    }

    #[test]
    fn kit_rows_and_length_edges() {
        let plan = Plan {
            bars: 2,
            channels: vec![
                ChannelPlan {
                    category: "kick".into(),
                    sample_path: "/s/k.wav".into(),
                    notes: vec![Note { start: 10, key: 36, ..Default::default() }],
                    ..Default::default()
                },
                ChannelPlan {
                    category: "clap".into(),
                    notes: vec![Note { start: 5, key: 39, ..Default::default() }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let defs = kit_channels(&plan);
        assert_eq!(defs[0].name, "Kick");
        assert_eq!(defs[0].instrument, InstrumentKind::Sampler);
        assert_eq!(defs[1].instrument, InstrumentKind::Clap);
        let pattern = kit_pattern(&plan);
        assert_eq!(pattern.length_ticks, 2 * 16 * TICKS_PER_STEP);
        assert_eq!(pattern.notes.len(), 2);
        assert_eq!((pattern.notes[0].channel, pattern.notes[1].channel), (1, 0)); // sorted by start

        // the pattern grows for longer steps, never shrinks
        let mut song = Song::default();
        song.patterns.push(Pattern { length_ticks: 1, ..Default::default() });
        set_channel_notes(&mut song, 0, 0, &[], 2);
        assert_eq!(song.patterns[0].length_ticks, 2 * 16 * TICKS_PER_STEP);
        set_channel_notes(&mut song, 0, 0, &[], 1);
        assert_eq!(song.patterns[0].length_ticks, 2 * 16 * TICKS_PER_STEP);
    }

    #[test]
    fn apply_names_and_playlist_edges() {
        let mut song = Song::default();
        song.mixer = vec![MixerTrack::default(); 3].into();
        song.patterns.push(Pattern { name: "Loop Starter #1".into(), ..Default::default() });
        song.patterns.push(Pattern { name: "Loop Starter #3".into(), ..Default::default() });
        assert_eq!(next_pattern_name(&song), "Loop Starter #2");
        assert!(channels_of(&song, -1).is_empty());
        assert!(channels_of(&song, 2).is_empty());
        set_channel_notes(&mut song, -1, 0, &[], 4); // no such pattern: nothing
        set_channel_notes(&mut song, 2, 0, &[], 4);
        assert_eq!(send_to_playlist(&mut song, 2, 0), -1);

        let plan = Plan {
            genre: "trap".into(),
            bpm: 140.0,
            swing: 0.25,
            bars: 2,
            channels: vec![
                ChannelPlan {
                    slot: "Kit 1".into(),
                    category: "kick".into(),
                    sample_path: "/s/k.wav".into(),
                    notes: vec![Note { start: 0, length: 10, key: 36, ..Default::default() }],
                    bars: 1,
                    ..Default::default()
                },
                ChannelPlan {
                    slot: "Kit 2".into(),
                    category: "clap".into(),
                    notes: vec![Note { start: 0, length: 10, key: 39, ..Default::default() }],
                    bars: 2,
                    ..Default::default()
                },
            ],
        };
        let p = apply(&mut song, &plan);
        assert_eq!(p, 2);
        assert_eq!(song.patterns[p as usize].length_ticks, 2 * 16 * TICKS_PER_STEP);
        assert_eq!((song.bpm, song.swing), (140.0, 0.25));
        let chans = channels_of(&song, p);
        assert_eq!(chans.len(), 2);
        assert_eq!(song.channels[chans[0] as usize].instrument, InstrumentKind::Sampler);
        assert_eq!(song.channels[chans[0] as usize].sample_path, "/s/k.wav");
        assert_eq!(song.channels[chans[1] as usize].instrument, InstrumentKind::Clap);
        // a negative position is the start; the channels leave Loop Starter
        assert_eq!(send_to_playlist(&mut song, p, -5), 0);
        assert_eq!(song.playlist[song.playlist.size() - 1].start, 0);
        assert!(channels_of(&song, p).is_empty());
        assert!(song.patterns[p as usize].loop_starter_genre.is_empty());
    }

    #[test]
    fn json_accessors_and_shuffle_edges() {
        let j = super::json::parse(r#"{"a": [1, "x"], "b": {"c": 2}, "d": true}"#).unwrap();
        assert!(j.is_object());
        assert_eq!(j.members().len(), 3);
        let a = j.get("a").unwrap();
        assert!(a.is_array());
        assert_eq!(a.items().len(), 2);
        assert_eq!(a.items()[0].as_f64(), Some(1.0));
        assert_eq!(a.items()[1].as_str(), Some("x"));
        assert_eq!(a.items()[1].as_f64(), None);
        assert_eq!(a.get("missing"), None);
        assert_eq!(a.as_str(), None);
        assert!(!a.is_object());
        assert!(a.members().is_empty()); // members of an array
        let b = j.get("b").unwrap();
        assert!(b.is_object());
        assert!(b.items().is_empty()); // items of an object
        assert_eq!(b.get("c").and_then(|v| v.as_f64()), Some(2.0));

        // shuffle: a permutation, stable for a seed, a no-op on empty / one element
        let mut one = [7];
        FlRand::new(3).shuffle(&mut one);
        assert_eq!(one, [7]);
        let mut empty: [u8; 0] = [];
        FlRand::new(3).shuffle(&mut empty);
        let mut v: Vec<u8> = (0..16).collect();
        let mut w = v.clone();
        FlRand::new(9).shuffle(&mut v);
        FlRand::new(9).shuffle(&mut w);
        assert_eq!(v, w);
        assert_ne!(v, (0..16).collect::<Vec<u8>>());
        let mut sorted = v.clone();
        sorted.sort();
        assert_eq!(sorted, (0..16).collect::<Vec<u8>>());
    }

    #[test]
    fn config_kit_and_template_edges() {
        let text = r#"{"genres": {"x": {
            "kit": {"kick": 2, "snare": "loud"},
            "size": [3, 6],
            "content": "loops",
            "templates": [
                {"host": "Other", "channels": [{"tool": "Drum", "label": "A"}]},
                {"host": "FLS", "channels": [
                    {"tool": "Audio", "label": "Audio"},
                    {"tool": "Drum", "label": "NoOpts"},
                    {"tool": "Drum", "label": "Kit 1"},
                    {"tool": "Drum"}]}],
            "oneshot_channels": {"Kit 1": {"options": ["kick", 5, "clap"]}}}}}"#;
        let c = parse_config(text).unwrap();
        let g = c.find("x").unwrap();
        assert_eq!(g.kit_weight("kick"), 2.0);
        assert_eq!(g.kit_weight("snare"), 1.0); // a non-number weight
        assert_eq!(g.kit_weight("ride"), -1.0);
        // only the FLS template's Drum channels with options become slots
        assert_eq!(g.kit_slots.len(), 1);
        assert_eq!(g.kit_slots[0].label, "Kit 1");
        assert_eq!(g.kit_slots[0].options, ["kick", "clap"]); // the number is skipped
        assert!(!g.has_content); // "content" must be an array
        assert_eq!(c.same_sample_block_count, 3); // the FL default
    }

    #[test]
    fn repeat_caps_at_a_beat_and_lane_priority() {
        let rhythm = ">..............."; // one hit in a 16-step bar
        let lane = Lane {
            main: LaneBar { rhythm: rhythm.into(), repeat: "7".repeat(16), ..Default::default() },
            ..Default::default()
        };
        let notes = lane_notes(&lane, 1, 0, 60);
        let every = TICKS_PER_STEP / 6; // '7' repeats every 1/6 of a step
        assert_eq!(notes.len(), (4 * TICKS_PER_STEP / every) as usize);
        assert_eq!((notes[0].start, notes[1].start), (0, every));
        assert!(notes.last().unwrap().start < 4 * TICKS_PER_STEP); // never past a beat
        // a later hit ends the repeats: the hit itself starts a new run
        let lane2 = Lane {
            main: LaneBar { rhythm: ">..>............".into(), repeat: "7".repeat(16), ..Default::default() },
            ..Default::default()
        };
        let notes2 = lane_notes(&lane2, 1, 0, 60);
        assert_eq!(notes2[3 * TICKS_PER_STEP as usize / every as usize].start, 3 * TICKS_PER_STEP);
        assert_eq!(notes2.len(), (3 * TICKS_PER_STEP / every + 4 * TICKS_PER_STEP / every) as usize);

        // lane_for: a lane naming the category first wins over one that only plays it later
        let preset = Preset {
            lanes: vec![
                Lane { kit: vec!["clap".into(), "snare".into()], ..Default::default() },
                Lane { kit: vec!["snare".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(preset.lane_for("snare").unwrap().kit[0], "snare");
        assert_eq!(preset.lane_for("clap").unwrap().kit[0], "clap");
        assert!(preset.lane_for("ride").is_none());
    }

    #[test]
    fn builtin_drums_and_folder_categories() {
        assert_eq!(builtin_drum_for("kick"), InstrumentKind::Kick);
        assert_eq!(builtin_drum_for("sub kick"), InstrumentKind::Kick);
        assert_eq!(builtin_drum_for("snare"), InstrumentKind::Snare);
        assert_eq!(builtin_drum_for("ghost snare"), InstrumentKind::Snare);
        assert_eq!(builtin_drum_for("rim"), InstrumentKind::Snare);
        assert_eq!(builtin_drum_for("clap"), InstrumentKind::Clap);
        for c in ["closed hat", "open hat", "ride", "crash", "percussion", "shaker", ""] {
            assert_eq!(builtin_drum_for(c), InstrumentKind::Hat, "{c}");
        }
        // the name says nothing: the last folder that does
        assert_eq!(classify_sample("Packs/Drums/Kicks/take 3.wav"), "kick");
        assert_eq!(classify_sample("Packs/Drums/Hats/one.wav"), "closed hat");
        assert_eq!(classify_sample("Packs/Vocals/Kick.wav"), ""); // a vocals folder is not a one-shot
        assert_eq!(classify_sample("Packs/Kit/Kick rr2.wav"), ""); // a kit's round robin
    }

    #[test]
    fn builtin_preset_styles() {
        let count = |g: &str| builtin_presets(g).len();
        assert_eq!(count("trap"), 2);
        assert_eq!(count("dubstep"), 3); // half also takes the trap rows
        assert_eq!(count("boom bap"), 2);
        assert_eq!(count("unknown genre"), 3); // four
        for (i, p) in builtin_presets("trap").iter().enumerate() {
            assert_eq!(p.name, format!("LYNX trap {}", i + 1));
            assert_eq!(p.genre, "trap");
            assert_eq!(p.lanes.len(), 6);
            assert!(p.lanes.iter().all(|l| !l.kit.is_empty()));
            assert!(!p.lanes[3].main.vel.is_empty()); // the hat's velocity row
        }
    }
}

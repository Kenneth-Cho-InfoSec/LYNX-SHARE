//! Port of src/core/BandFormat.cpp and BandFormat.h: GarageBand project (.band) reader. Clean-room, read-only.
//!
//! A .band is a macOS package. The song is in Logic Pro's project format; this module reads the song bytes, the
//! keyed-archive property lists around them, the summary plists, the Sampler instrument files and the song's tracks.

use crate::xml;

pub const PPQ: i32 = 960; // the song's ticks per quarter note

const MAGIC: [u8; 4] = [0x23, 0x47, 0xC0, 0xAB];
const ROOT_HEADER: usize = 24;
const RECORD_HEADER: usize = 36;
const REGION_ORIGIN: i64 = 34560; // placement positions: 34560 + tick (9 bars of 4/4 at 960 PPQ)
const EVENT_ORIGIN: i64 = 38400; // note, tempo, signature and marker positions: 38400 + tick

fn u16_at(p: &[u8], at: usize) -> u16 {
    p[at] as u16 | ((p[at + 1] as u16) << 8)
}
fn u32_at(p: &[u8], at: usize) -> u32 {
    p[at] as u32 | ((p[at + 1] as u32) << 8) | ((p[at + 2] as u32) << 16) | ((p[at + 3] as u32) << 24)
}

#[derive(Clone, Copy)]
struct Record<'a> {
    tag: [u8; 4],
    class_id: u16,
    idx: u32,
    ordinal: u32,
    raw: usize, // header offset; the payload follows at +36
    size: usize,
    data: &'a [u8],
}

impl<'a> Record<'a> {
    fn pay(&self) -> &'a [u8] {
        &self.data[self.raw + RECORD_HEADER..self.raw + RECORD_HEADER + self.size]
    }
    fn is(&self, t: &[u8; 4]) -> bool {
        &self.tag == t
    }
    fn seq(&self) -> u32 {
        self.idx >> 18
    }
}

fn has_magic(d: &[u8]) -> bool {
    d.len() >= ROOT_HEADER && d[0..4] == MAGIC
}
fn modern_header(d: &[u8]) -> bool {
    has_magic(d) && u32_at(d, 0x10) as usize == d.len() - ROOT_HEADER
}

fn walk(d: &[u8]) -> Option<Vec<Record<'_>>> {
    if !modern_header(d) {
        return None;
    }
    let mut out = Vec::new();
    let mut at = ROOT_HEADER;
    while at + RECORD_HEADER <= d.len() {
        let mut tag = [0u8; 4];
        tag.copy_from_slice(&d[at..at + 4]);
        let r = Record {
            tag,
            class_id: u16_at(d, at + 6),
            idx: u32_at(d, at + 8),
            ordinal: u32_at(d, at + 0x0C),
            size: u32_at(d, at + 0x1C) as usize,
            raw: at,
            data: d,
        };
        if r.size > d.len() - at - RECORD_HEADER {
            return None;
        }
        out.push(r);
        at += RECORD_HEADER + r.size;
    }
    if at != d.len() {
        return None;
    }
    Some(out)
}

// ---- property lists ---------------------------------------------------------------------------------------------

fn base64_value(c: u8) -> i32 {
    match c {
        b'A'..=b'Z' => (c - b'A') as i32,
        b'a'..=b'z' => (c - b'a') as i32 + 26,
        b'0'..=b'9' => (c - b'0') as i32 + 52,
        b'+' => 62,
        b'/' => 63,
        _ => -1,
    }
}

fn base64(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &c in text {
        let v = base64_value(c);
        if v < 0 {
            continue; // whitespace, padding
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Plist {
    pub values: Vec<(String, String)>,
    pub data: Vec<Vec<u8>>,
}

impl Plist {
    pub fn value(&self, key: &str) -> String {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
    }
}

fn read_xml_plist(bytes: &[u8]) -> Option<Plist> {
    let mut doc = xml::Document::default();
    doc.parse(String::from_utf8_lossy(bytes).into_owned()).ok()?;
    let root = doc.root()?;
    if root.name() != "plist" {
        return None;
    }
    let mut out = Plist::default();
    if let Some(dict) = root.child("dict") {
        let kids = dict.children("");
        let mut i = 0;
        while i + 1 < kids.len() {
            if kids[i].name() != "key" {
                i += 1;
                continue;
            }
            let v = &kids[i + 1];
            let ty = v.name();
            if ty == "string" || ty == "integer" || ty == "real" {
                out.values.push((kids[i].text(), v.text()));
            } else if ty == "true" || ty == "false" {
                out.values.push((kids[i].text(), ty.to_string()));
            }
            i += 1;
        }
    }
    fn collect(e: &xml::Element, out: &mut Plist) {
        for c in e.children("") {
            if c.name() == "data" {
                out.data.push(base64(c.text().as_bytes()));
            } else {
                collect(&c, out);
            }
        }
    }
    collect(&root, &mut out);
    Some(out)
}

struct BinaryPlist<'a> {
    b: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    count: usize,
    top: usize,
    table: usize,
}

impl<'a> BinaryPlist<'a> {
    fn uint(&self, at: usize, size: usize) -> u64 {
        let mut v = 0u64;
        for k in 0..size {
            v = (v << 8) | *self.b.get(at + k).unwrap_or(&0) as u64;
        }
        v
    }
    fn valid(&self, at: usize, size: usize) -> bool {
        at <= self.b.len() && size <= self.b.len() - at
    }
    fn offset_of(&self, object: usize) -> Option<usize> {
        if object >= self.count || !self.valid(self.table + object * self.offset_size, self.offset_size) {
            return None;
        }
        let at = self.uint(self.table + object * self.offset_size, self.offset_size) as usize;
        if at < self.table { Some(at) } else { None }
    }
    // an object's marker, its length (or int size) and where its body starts
    fn header(&self, at: usize) -> Option<(u8, usize, usize)> {
        if !self.valid(at, 1) {
            return None;
        }
        let marker = self.b[at];
        let mut length = (marker & 0x0F) as usize;
        let mut body = at + 1;
        let ty = marker >> 4;
        if length == 0x0F && ty != 0x0 && ty != 0x1 && ty != 0x2 && ty != 0x3 {
            if !self.valid(body, 1) || (self.b[body] >> 4) != 0x1 {
                return None;
            }
            let size = 1usize << (self.b[body] & 0x0F);
            if size > 8 || !self.valid(body + 1, size) {
                return None;
            }
            length = self.uint(body + 1, size) as usize;
            body += 1 + size;
        }
        Some((marker, length, body))
    }
    fn scalar(&self, object: usize) -> Option<String> {
        let at = self.offset_of(object)?;
        let (marker, length, body) = self.header(at)?;
        match marker >> 4 {
            0x0 => match marker {
                0x08 => Some("false".into()),
                0x09 => Some("true".into()),
                _ => None,
            },
            0x1 => {
                let size = 1usize << length;
                if size > 8 || !self.valid(body, size) {
                    return None;
                }
                Some((self.uint(body, size) as i64).to_string())
            }
            0x2 => {
                let size = 1usize << length;
                if !self.valid(body, size) {
                    return None;
                }
                let v = if size == 8 {
                    f64::from_bits(self.uint(body, 8))
                } else if size == 4 {
                    f32::from_bits(self.uint(body, 4) as u32) as f64
                } else {
                    0.0
                };
                Some(format_g17(v))
            }
            0x5 => {
                if !self.valid(body, length) {
                    return None;
                }
                Some(String::from_utf8_lossy(&self.b[body..body + length]).into_owned())
            }
            0x6 => {
                if length > self.b.len() || !self.valid(body, length * 2) {
                    return None;
                }
                // UTF-16 BE → UTF-8 (BMP)
                let mut out = String::new();
                for k in 0..length {
                    let c = self.uint(body + 2 * k, 2) as u32;
                    out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                }
                Some(out)
            }
            _ => None,
        }
    }
}

// C's "%.17g", near enough for the numbers a plist holds (they are parsed back as numbers)
fn format_g17(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let neg = v < 0.0;
    let s = format!("{:.16e}", v.abs());
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let mut digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if neg { "-" } else { "" };
    if exp < -4 || exp >= 17 {
        let mut m = String::new();
        m.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            m.push('.');
            m.push_str(&digits[1..]);
        }
        format!("{sign}{m}e{}{:02}", if exp < 0 { "-" } else { "+" }, exp.abs())
    } else {
        let point = exp + 1;
        let mut out = String::from(sign);
        if point <= 0 {
            out.push_str("0.");
            out.push_str(&"0".repeat((-point) as usize));
            out.push_str(&digits);
        } else if point as usize >= digits.len() {
            out.push_str(&digits);
            out.push_str(&"0".repeat(point as usize - digits.len()));
        } else {
            out.push_str(&digits[..point as usize]);
            out.push('.');
            out.push_str(&digits[point as usize..]);
        }
        out
    }
}

fn read_binary_plist(bytes: &[u8]) -> Option<Plist> {
    if bytes.len() < 40 || &bytes[0..8] != b"bplist00" {
        return None;
    }
    let t = bytes.len() - 32;
    let mut p = BinaryPlist {
        b: bytes,
        offset_size: bytes[t + 6] as usize,
        ref_size: bytes[t + 7] as usize,
        count: 0,
        top: 0,
        table: 0,
    };
    p.count = p.uint(t + 8, 8) as usize;
    p.top = p.uint(t + 16, 8) as usize;
    p.table = p.uint(t + 24, 8) as usize;
    if p.offset_size < 1
        || p.offset_size > 8
        || p.ref_size < 1
        || p.ref_size > 8
        || p.count == 0
        || p.count > bytes.len()
        || p.table >= t
        || !p.valid(p.table, p.count * p.offset_size)
    {
        return None;
    }
    let mut out = Plist::default();
    // every data object, in object order
    for k in 0..p.count {
        if let Some(at) = p.offset_of(k) {
            if let Some((marker, length, body)) = p.header(at) {
                if (marker >> 4) == 0x4 && p.valid(body, length) {
                    out.data.push(bytes[body..body + length].to_vec());
                }
            }
        }
    }
    // the top dictionary's scalars
    if let Some(at) = p.offset_of(p.top) {
        if let Some((marker, length, body)) = p.header(at) {
            if (marker >> 4) == 0xD && length <= p.count && p.valid(body, 2 * length * p.ref_size) {
                for k in 0..length {
                    let key = p.scalar(p.uint(body + k * p.ref_size, p.ref_size) as usize);
                    let value = p.scalar(p.uint(body + (length + k) * p.ref_size, p.ref_size) as usize);
                    if let (Some(key), Some(value)) = (key, value) {
                        out.values.push((key, value));
                    }
                }
            }
        }
    }
    Some(out)
}

pub fn read_plist(bytes: &[u8]) -> Option<Plist> {
    if bytes.len() >= 8 && &bytes[0..8] == b"bplist00" { read_binary_plist(bytes) } else { read_xml_plist(bytes) }
}

// ---- song -------------------------------------------------------------------------------------------------------

fn text(p: &[u8], n: usize) -> String {
    let n = n.min(p.len());
    let mut end = n;
    while end > 0 && p[end - 1] == 0 {
        end -= 1;
    }
    String::from_utf8_lossy(&p[..end]).into_owned()
}

struct SeqName {
    name: String,
    end: usize, // raw offset after the name, padded to even
}

fn seq_name(r: &Record) -> Option<SeqName> {
    if r.size < 0x14 {
        return None;
    }
    let n = u16_at(r.data, r.raw + 0x34) as usize;
    if 0x36 + n > RECORD_HEADER + r.size {
        return None;
    }
    Some(SeqName { name: text(&r.data[r.raw + 0x36..], n), end: 0x36 + n + (n & 1) })
}

fn is_placement(e: &[u8], left: usize) -> bool {
    left >= 0x50
        && (e[0] == 0x20 || e[0] == 0x24)
        && e[1] == 0
        && e[2] == 0
        && e[3] == 0
        && u32_at(e, 4) >= REGION_ORIGIN as u32
        && e[0x16] == 0
        && e[0x17] == 0x89
        && e[0x37] == 0x8A
        && u16_at(e, 0x14) >= 1
}

#[derive(Clone, Copy)]
struct Placement {
    audio: bool,
    track: i32, // 1-based arrange row
    start: i64,
    child: u32, // MIDI: the content sequence
    region_k: u32,
    file: u32,
}

fn placements_in(r: &Record) -> Vec<Placement> {
    let mut out = Vec::new();
    let b = r.pay();
    let mut o = 0;
    while o + 0x50 <= r.size {
        if !is_placement(&b[o..], r.size - o) {
            o += 4;
            continue;
        }
        let child = u32_at(b, o + 0x20);
        out.push(Placement {
            audio: b[o] == 0x24,
            track: u16_at(b, o + 0x14) as i32,
            start: u32_at(b, o + 4) as i64 - REGION_ORIGIN,
            child: if child == 0xFFFF_FFFF { child } else { child / 4 },
            region_k: u32_at(b, o + 0x28),
            file: u32_at(b, o + 0x2C) / 4,
        });
        o += 0x50;
    }
    out
}

fn read_events(r: &Record, region: &mut Region) {
    let b = r.pay();
    let extended = |o: usize, mut size: usize| {
        if b[o + 1] == 0x40 {
            while o + size + 16 <= r.size
                && (b[o + size + 7] == 0xA3 || b[o + size + 7] == 0xA4 || b[o + size + 7] == 0xA7)
            {
                size += 16;
            }
        }
        size
    };
    let mut o = 0;
    while o + 16 <= r.size {
        let status = b[o];
        if status == 0xF1 {
            return;
        }
        if (status & 0xF0) == 0x90 {
            if o + 32 > r.size {
                return;
            }
            let mut n = Note::default();
            n.tick = u32_at(b, o + 4) as i64 - EVENT_ORIGIN;
            n.velocity = (b[o + 0x0B] as i32).clamp(1, 127);
            n.key = (b[o + 0x0C] as i32).clamp(0, 127);
            n.length = (u32_at(b, o + 0x1C) as i64).max(1);
            if n.tick < 0 || (region.length > 0 && n.tick >= region.length) {
                region.hidden_notes += 1;
            } else {
                region.notes.push(n);
            }
            o += extended(o, 32);
            continue;
        }
        let family = status & 0xF0;
        if family == 0x80
            || family == 0xA0
            || family == 0xB0
            || family == 0xD0
            || family == 0xE0
            || (0x50..=0x57).contains(&status)
        {
            region.controller_events += 1;
            o += extended(o, 16);
            continue;
        }
        if status == 0x32 && o + 32 <= r.size && b[o + 0x17] == 0x88 {
            o += 32;
            continue;
        }
        region.pattern_content = true; // (Smart Drums and Drummer regions: their pattern events)
        return;
    }
}

fn generic_strip_name(name: &str, prefix: &str) -> Option<i32> {
    let n = prefix.len();
    if name.len() <= n + 1 || !name.starts_with(prefix) || name.as_bytes()[n] != b' ' {
        return None;
    }
    let mut v = 0;
    for c in name[n + 1..].bytes() {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as i32;
    }
    Some(v)
}

fn is_generic(name: &str, prefix: &str) -> bool {
    generic_strip_name(name, prefix).is_some()
}

fn system_strip_name(name: &str) -> bool {
    is_generic(name, "Aux")
        || is_generic(name, "Bus")
        || name == "Output"
        || name == "Stereo Out"
        || name == "Master"
        || name == "Prelisten"
        || name == "Preview"
        || name == "Click"
}

// ---- public model -----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Note {
    pub tick: i64,
    pub key: i32,
    pub velocity: i32,
    pub length: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Region {
    pub audio: bool,
    pub name: String,
    pub start: i64,
    pub length: i64,
    pub notes: Vec<Note>,
    pub hidden_notes: i32,
    pub controller_events: i32,
    pub pattern_content: bool,
    pub folder: bool,
    pub file: String,
    pub trim_samples: i64,
    pub length_samples: i64,
    pub fades: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    pub audio: bool,
    pub volume: i32,
    pub pan: i32,
    pub volume_known: bool,
    pub muted: bool,
    pub regions: Vec<Region>,
    pub patch: String,
    pub category: String,
    pub unit: String,
    pub sampler_instrument: String,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            name: String::new(),
            audio: false,
            volume: 90,
            pan: 64,
            volume_known: false,
            muted: false,
            regions: Vec::new(),
            patch: String::new(),
            category: String::new(),
            unit: String::new(),
            sampler_instrument: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub title: String,
    pub bpm: f64,
    pub numerator: i32,
    pub denominator: i32,
    pub sample_rate: f64,
    pub key_root: i32,
    pub key_minor: bool,
    pub tempo_changes: Vec<(i64, f64)>,
    pub meters: Vec<(i64, (i32, i32))>,
    pub markers: Vec<(i64, String)>,
    pub tracks: Vec<Track>,
    pub version: String,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            title: String::new(),
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            sample_rate: 44100.0,
            key_root: -1,
            key_minor: false,
            tempo_changes: Vec::new(),
            meters: Vec::new(),
            markers: Vec::new(),
            tracks: Vec::new(),
            version: String::new(),
        }
    }
}

pub fn is_song_data(data: &[u8]) -> bool {
    walk(data).is_some()
}

pub fn song_from_project_data(file: &[u8]) -> Result<Vec<u8>, String> {
    const LEGACY: &str = "a project from GarageBand 6–11 (or older): this layout is not readable yet; open and save it in GarageBand 10 or GarageBand for iOS, or export its tracks";
    if has_magic(file) {
        if !modern_header(file) {
            return Err(LEGACY.into());
        }
        return Ok(file.to_vec());
    }
    let Some(plist) = read_plist(file) else { return Err("not a GarageBand project file".into()) };
    let mut best: Option<&Vec<u8>> = None;
    for d in &plist.data {
        if has_magic(d) && best.map_or(true, |b| d.len() > b.len()) {
            best = Some(d);
        }
    }
    let Some(best) = best else { return Err("the GarageBand project holds no song".into()) };
    if !modern_header(best) {
        return Err(LEGACY.into());
    }
    Ok(best.clone())
}

pub fn parse_song(song: &[u8]) -> Result<Project, String> {
    let Some(records) = walk(song) else {
        return Err(if has_magic(song) {
            "a damaged or unknown GarageBand song layout".into()
        } else {
            "not a GarageBand song".into()
        });
    };

    let mut p = Project::default();
    p.version = format!("{:02x}{:02x}", song[4], song[5]);

    // the song record: the initial tempo (u32 BPM × 10000 @raw+0x3A6) and the sample rate (u16 @payload+0x11E)
    for r in &records {
        if r.is(b"gnoS") {
            if r.size + RECORD_HEADER >= 0x3AA {
                let t = u32_at(r.data, r.raw + 0x3A6);
                if (100000..=9990000).contains(&t) {
                    p.bpm = t as f64 / 10000.0;
                }
            }
            if r.size >= 0x120 {
                let rate = u16_at(r.pay(), 0x11E) as i32 + 15660;
                if rate == 44100 || rate == 48000 {
                    p.sample_rate = rate as f64;
                }
            }
            break;
        }
    }

    use std::collections::BTreeMap;
    let mut seq_names: BTreeMap<u32, &Record> = BTreeMap::new(); // content sequences (class 0x17)
    let mut seq_events: BTreeMap<u32, &Record> = BTreeMap::new();
    for r in &records {
        if r.class_id != 0x17 {
            continue;
        }
        if r.is(b"qeSM") {
            seq_names.entry(r.seq()).or_insert(r);
        } else if r.is(b"qSvE") {
            seq_events.entry(r.seq()).or_insert(r);
        }
    }

    // tempo map (class 3, events 0x60) and signature (class 1)
    for r in &records {
        if !r.is(b"qSvE") {
            continue;
        }
        let b = r.pay();
        if r.class_id == 3 && r.idx == 0 && r.size >= 32 && b[0] == 0x60 {
            let mut o = 0;
            while o + 32 <= r.size && b[o] == 0x60 {
                let tick = u32_at(b, o + 4) as i64 - EVENT_ORIGIN;
                let bpm = u32_at(b, o + 0x10) as f64 / 10000.0;
                if bpm > 0.0 && o != 0 {
                    let last = p.tempo_changes.last().map(|x| x.1).unwrap_or(p.bpm);
                    if (bpm - last).abs() > 1e-6 {
                        p.tempo_changes.push((tick.max(0), bpm));
                    }
                }
                o += 32;
            }
        } else if r.class_id == 1 && r.idx == 0 && r.size >= 32 + 48 && b[0] == 0x32 && b[0x17] == 0x88 {
            // GarageBand for iOS 2.3+ starts this sequence with a 32-byte settings event, then 48-byte signatures
            let mut first = true;
            let mut o = 32;
            while o + 48 <= r.size && b[o] == 0x30 {
                let n = b[o + 0x0C] as i32;
                let e = b[o + 0x0B] as i32;
                if (1..=64).contains(&n) && (0..=5).contains(&e) {
                    if first {
                        first = false;
                        p.numerator = n;
                        p.denominator = 1 << e;
                    } else {
                        p.meters.push(((u32_at(b, o + 4) as i64 - EVENT_ORIGIN).max(0), (n, 1 << e)));
                    }
                }
                o += 48;
            }
        } else if r.class_id == 1 && r.idx == 0 && r.size >= 80 + 16 {
            let num = b[0x0C] as i32;
            let exp = b[0x0B] as i32;
            if (1..=64).contains(&num) && (0..=5).contains(&exp) {
                p.numerator = num;
                p.denominator = 1 << exp;
            }
            let mut o = 80;
            while o + 48 <= r.size && b[o] == 0x30 {
                let n = b[o + 0x0C] as i32;
                let e = b[o + 0x0B] as i32;
                if (1..=64).contains(&n) && (0..=5).contains(&e) {
                    p.meters.push(((u32_at(b, o + 4) as i64 - EVENT_ORIGIN).max(0), (n, 1 << e)));
                }
                o += 48;
            }
        } else if r.class_id == 0x16 && r.size >= 48 && b[0] == 0x12 {
            // markers: 48-byte events (position, link id @+0x10); names in the RTF text records keyed by that id
            let mut names: BTreeMap<u16, String> = BTreeMap::new();
            for t in &records {
                if !t.is(b"qSxT") {
                    continue;
                }
                let body = String::from_utf8_lossy(&t.data[t.raw..t.raw + t.size + RECORD_HEADER]);
                let Some(at) = body.find("\\cf2 ") else { continue };
                let end = body[at..].find('}').map(|x| x + at);
                let mut name = body[at + 5..end.unwrap_or(body.len())].to_string();
                while name.ends_with('\n') || name.ends_with(' ') {
                    name.pop();
                }
                names.insert(u16_at(t.data, t.raw + 0x0A), name);
            }
            let mut o = 0;
            while o + 48 <= r.size && b[o] == 0x12 {
                let id = u32_at(b, o + 0x10) as u16;
                p.markers.push(((u32_at(b, o + 4) as i64 - EVENT_ORIGIN).max(0), names.get(&id).cloned().unwrap_or_default()));
                o += 48;
            }
        }
    }

    // the arrangement's sequence: the one holding the most region placements outside the automation holders
    let mut by_seq: BTreeMap<u32, Vec<Placement>> = BTreeMap::new();
    for r in &records {
        if r.is(b"qSvE") && r.class_id == 0x17 {
            for pl in placements_in(r) {
                by_seq.entry(r.seq()).or_default().push(pl);
            }
        }
    }
    let automation = |child: u32| -> bool {
        let Some(it) = seq_names.get(&child) else { return false };
        match seq_name(it) {
            Some(n) => !n.name.is_empty() && n.name.starts_with('*'),
            None => false,
        }
    };
    let mut root: u32 = 0;
    let mut root_count = 0usize;
    for (&seq, list) in &by_seq {
        let count = list.iter().filter(|pl| pl.audio || !automation(pl.child)).count();
        if count > root_count {
            root = seq;
            root_count = count;
        }
    }

    // arrange rows (karT idx 0x40000, populated): row order, channel slot, mute
    #[derive(Clone, Copy)]
    struct Row {
        row: i32,
        slot: u32,
        muted: bool,
        row_type: i32,
    }
    let mut rows: Vec<Row> = Vec::new();
    for r in &records {
        if r.is(b"karT") && r.idx == 0x40000 && u16_at(r.data, r.raw + 0x14) == 0 && r.size >= 0x0C {
            rows.push(Row {
                row: u16_at(r.data, r.raw + 0x12) as i32,
                slot: u32_at(r.data, r.raw + 0x2C),
                muted: (r.data[r.raw + 0x27] & 1) != 0,
                row_type: r.data[r.raw + 0x24] as i32,
            });
        }
    }
    rows.sort_by_key(|r| r.row);

    // environment objects: channel-strip names by slot
    let mut strip_names: BTreeMap<u32, String> = BTreeMap::new();
    for r in &records {
        if r.is(b"ivnE") && r.size > 0xA0 {
            let n = u16_at(r.pay(), 0x9E) as usize;
            if 0xA0 + n <= r.size {
                strip_names.insert(r.idx >> 16, text(&r.pay()[0xA0..], n));
            }
        }
    }
    // mixer strips (OCuA, full strips): name (16 bytes @pay+0x3C), fader @+0x55, pan @+0x59
    let mut strips: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let mut strip_numbers: BTreeMap<String, u32> = BTreeMap::new();
    for r in &records {
        if r.is(b"OCuA") && r.size > 0x78 && u16_at(r.pay(), 0x0A) == 0x1235 && r.pay()[4] != 0xFF {
            let raw = &r.pay()[0x3C..0x3C + 16];
            let name_bytes = {
                let mut end = 16;
                while end > 0 && raw[end - 1] == 0 {
                    end -= 1;
                }
                &raw[..end]
            };
            let first = name_bytes.iter().position(|&c| c != b' ' && c != 0xA5);
            let name = match first {
                Some(f) => String::from_utf8_lossy(&name_bytes[f..]).into_owned(),
                None => String::new(),
            };
            strips.entry(name.clone()).or_insert((r.pay()[0x55] as i32, r.pay()[0x59] as i32));
            strip_numbers.entry(name).or_insert(r.ordinal >> 16);
        }
    }
    // a strip's plugin records (UCuA)
    #[derive(Clone, Default)]
    struct Plugins {
        setting: String,
        unit: String,
        patch: String,
        category: String,
    }
    let mut plugins_of: BTreeMap<u32, Plugins> = BTreeMap::new();
    {
        let name = |p: &[u8], max: usize| -> String {
            let mut n = 0;
            while n < max && n < p.len() && p[n] != 0 {
                if p[n] < 0x20 || p[n] == 0x7F {
                    return String::new();
                }
                n += 1;
            }
            if n < max { String::from_utf8_lossy(&p[..n]).into_owned() } else { String::new() }
        };
        let ends_with = |s: &str, tail: &str| s.len() > tail.len() && s.ends_with(tail);
        for r in &records {
            if !r.is(b"UCuA") || r.size < 0x90 || u16_at(r.pay(), 0x0A) != 0x1235 {
                continue;
            }
            let plugins = plugins_of.entry(r.ordinal >> 16).or_default();
            let slot = u16_at(r.data, r.raw + 0x12);
            if slot == 2 && r.size >= 0x9C + 32 - RECORD_HEADER {
                let setting = name(&r.pay()[0x0E..], 64);
                if ends_with(&setting, ".exs") {
                    plugins.setting = setting;
                }
                plugins.unit = name(&r.data[r.raw + 0x9C..], 32);
            } else if slot == 0x10 {
                let patch = name(&r.pay()[0x10..], 64);
                for ext in [".cst", ".patch"] {
                    if ends_with(&patch, ext) {
                        plugins.patch = patch[..patch.len() - ext.len()].to_string();
                        plugins.category = name(&r.pay()[0x50..], 32);
                    }
                }
            }
        }
    }

    // audio regions (gRuA by (file, region number)) and files (lFuA: UTF-16 name, u16 count @pay+0x08)
    let mut audio_regions: BTreeMap<(u32, u32), &Record> = BTreeMap::new();
    let mut files: BTreeMap<u32, String> = BTreeMap::new();
    for r in &records {
        if r.idx % 0x40000 != 0 {
            continue;
        }
        if r.is(b"gRuA") && r.ordinal % 0x10000 == 0 && r.size >= 0x4C {
            audio_regions.entry((r.idx / 0x40000, r.ordinal >> 16)).or_insert(r);
        } else if r.is(b"lFuA") && r.size >= 0x0A && !files.contains_key(&(r.idx / 0x40000)) {
            let n = u16_at(r.pay(), 8) as usize;
            if 0x0A + 2 * n > r.size {
                continue;
            }
            let mut name = String::new();
            let mut k = 0;
            while k < n {
                let mut c = u16_at(r.pay(), 0x0A + 2 * k) as u32;
                if (0xD800..=0xDBFF).contains(&c) && k + 1 < n {
                    let lo = u16_at(r.pay(), 0x0A + 2 * (k + 1)) as u32;
                    c = 0x10000 + ((c - 0xD800) << 10) + (lo.wrapping_sub(0xDC00));
                    k += 1;
                }
                name.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                k += 1;
            }
            files.insert(r.idx / 0x40000, name);
        }
    }

    let empty: Vec<Placement> = Vec::new();
    let placed = by_seq.get(&root).unwrap_or(&empty);
    // the tracks, in arrange order; rows of the Output / Aux / Master strips are not tracks
    let mut tracks: Vec<(Row, Track)> = Vec::new();
    for row in &rows {
        let strip_name = strip_names.get(&row.slot).cloned().unwrap_or_default();
        let any = placed.iter().any(|pl| pl.track == row.row + 1);
        if row.row_type == 3 || (!any && system_strip_name(&strip_name)) {
            continue;
        }
        let mut t = Track { muted: row.muted, ..Default::default() };
        for pl in placed {
            if pl.track != row.row + 1 {
                continue;
            }
            let mut region = Region { audio: pl.audio, start: pl.start.max(0), ..Default::default() };
            if pl.audio {
                t.audio = true;
                if let Some(f) = files.get(&pl.file) {
                    region.file = f.clone();
                }
                let g = audio_regions.get(&(pl.file, pl.region_k)).or_else(|| audio_regions.get(&(pl.file, 0)));
                let (Some(g), false) = (g, region.file.is_empty()) else { continue };
                let pay = g.pay();
                region.trim_samples = u32_at(pay, 0x06) as i64;
                region.length_samples = u32_at(pay, 0x16) as i64;
                let n = u16_at(pay, 0x4A) as usize;
                if 0x4C + n <= g.size {
                    region.name = text(&pay[0x4C..], n);
                }
                let raw = &g.data[g.raw..g.raw + g.size + RECORD_HEADER];
                region.fades = raw.windows(4).any(|w| w == b"EDAF");
                if region.length_samples <= 0 {
                    continue;
                }
            } else {
                if automation(pl.child) {
                    continue;
                }
                let Some(names) = seq_names.get(&pl.child) else { continue };
                let Some(n) = seq_name(names) else { continue };
                if n.end + 0x40 > names.size + RECORD_HEADER {
                    continue;
                }
                region.name = n.name;
                region.length = u32_at(names.data, names.raw + n.end + 0x3C) as i64;
                if by_seq.get(&pl.child).is_some_and(|v| !v.is_empty()) {
                    region.folder = true; // a folder / take folder: a sequence of regions
                } else if let Some(events) = seq_events.get(&pl.child) {
                    read_events(events, &mut region);
                }
                if region.length <= 0 {
                    let mut end = 0i64;
                    for note in &region.notes {
                        end = end.max(note.tick + note.length);
                    }
                    region.length = end.max(PPQ as i64);
                }
            }
            t.regions.push(region);
        }
        t.regions.sort_by_key(|r| r.start);
        // the name: the strip's when the user named it, else the first region's, else a numbered default
        if !strip_name.is_empty()
            && !is_generic(&strip_name, "Inst")
            && !is_generic(&strip_name, "Audio")
            && !system_strip_name(&strip_name)
        {
            t.name = strip_name.clone();
        } else if let Some(front) = t.regions.first() {
            if !front.name.is_empty() {
                t.name = front.name.clone();
                if front.audio {
                    while t.name.len() > 2
                        && t.name.as_bytes()[t.name.len() - 2] == b'.'
                        && t.name.as_bytes()[t.name.len() - 1].is_ascii_digit()
                    {
                        t.name.truncate(t.name.len() - 2); // "Audio Recorder.2" → "Audio Recorder"
                    }
                }
            }
        }
        if !t.audio && t.regions.is_empty() && is_generic(&strip_name, "Audio") {
            t.audio = true;
        }
        tracks.push((*row, t));
    }

    // each track's fader and pan: its channel strip
    let mut strip_of: BTreeMap<u32, String> = BTreeMap::new();
    {
        let mut kind_of_slot: BTreeMap<u32, bool> = BTreeMap::new();
        for (row, t) in &tracks {
            kind_of_slot.insert(row.slot, t.audio);
        }
        for (&slot, name) in &strip_names {
            if is_generic(name, "Inst") {
                kind_of_slot.entry(slot).or_insert(false);
            } else if is_generic(name, "Audio") {
                kind_of_slot.entry(slot).or_insert(true);
            }
        }
        let mut inst_count = 0;
        let mut audio_count = 0;
        for (&slot, &audio) in &kind_of_slot {
            let name = strip_names.get(&slot).map(String::as_str).unwrap_or("");
            let prefix = if audio { "Audio" } else { "Inst" };
            let counter = if let Some(number) = generic_strip_name(name, prefix) {
                if audio {
                    audio_count = number;
                } else {
                    inst_count = number;
                }
                number
            } else if audio {
                audio_count += 1;
                audio_count
            } else {
                inst_count += 1;
                inst_count
            };
            strip_of.insert(slot, format!("{prefix} {counter}"));
        }
    }
    let mut instruments = 0;
    let mut audios = 0;
    for (row, t) in &mut tracks {
        if let Some(s) = strip_of.get(&row.slot) {
            if let Some(m) = strips.get(s) {
                t.volume = m.0;
                t.pan = m.1;
                t.volume_known = true;
            }
            if let Some(n) = strip_numbers.get(s) {
                if let Some(pl) = plugins_of.get(n) {
                    if !t.audio {
                        t.patch = pl.patch.clone();
                        t.category = pl.category.clone();
                        t.unit = pl.unit.clone();
                        if t.unit == "Sampler" || t.unit == "EXS24" {
                            t.sampler_instrument = pl.setting.clone();
                        }
                    }
                }
            }
        }
        if t.name.is_empty() && !t.patch.is_empty() {
            t.name = t.patch.clone(); // (GarageBand shows its patch's name)
        }
        if t.name.is_empty() {
            if t.audio {
                audios += 1;
                t.name = format!("Audio {audios}");
            } else {
                instruments += 1;
                t.name = format!("Instrument {instruments}");
            }
        }
    }
    p.tracks = tracks.into_iter().map(|(_, t)| t).collect();
    Ok(p)
}

pub fn apply_metadata(bytes: &[u8], project: &mut Project) {
    let Some(plist) = read_plist(bytes) else { return };
    let number = |key: &str| -> Option<f64> {
        let v = plist.value(key);
        if v.is_empty() {
            return None;
        }
        let d = strtod_prefix(&v)?;
        if d.is_finite() { Some(d) } else { None }
    };
    let first = |keys: &[&str]| -> String {
        for k in keys {
            let v = plist.value(k);
            if !v.is_empty() {
                return v;
            }
        }
        String::new()
    };
    if let Some(title) = non_empty(first(&["com_apple_garageband_metadata_songTitle"])) {
        project.title = title;
    }
    let num = number("com_apple_garageband_metadata_songSignatureNominator")
        .or_else(|| number("SongSignatureNumerator"));
    let den = number("com_apple_garageband_metadata_songSignatureDeNominator")
        .or_else(|| number("SongSignatureDenominator"));
    if let (Some(num), Some(den)) = (num, den) {
        if (1.0..=64.0).contains(&num) && [1.0, 2.0, 4.0, 8.0, 16.0, 32.0].contains(&den) {
            project.numerator = num as i32;
            project.denominator = den as i32;
        }
    }
    if let Some(rate) = number("SampleRate") {
        if (8000.0..=384000.0).contains(&rate) {
            project.sample_rate = rate;
        }
    }
    let key = first(&["com_apple_garageband_metadata_songKey", "SongKey"]);
    project.key_root = key_root_of(&key);
    let gender = first(&["com_apple_garageband_metadata_songGender", "SongGenderKey"]).to_lowercase();
    project.key_minor = gender == "minor";
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

fn strtod_prefix(s: &str) -> Option<f64> {
    let t = s.trim_start();
    for end in (1..=t.len()).rev() {
        if !t.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = t[..end].parse::<f64>() {
            return Some(v);
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct ExsZone {
    pub sample: String,
    pub root_key: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub low_velocity: i32,
    pub high_velocity: i32,
    pub fine_tune: i32, // cents
}

impl Default for ExsZone {
    fn default() -> Self {
        Self { sample: String::new(), root_key: 60, low_key: 0, high_key: 127, low_velocity: 0, high_velocity: 127, fine_tune: 0 }
    }
}

pub fn read_exs(bytes: &[u8]) -> Option<Vec<ExsZone>> {
    const CHUNK_HEADER: usize = 84;
    struct RawZone {
        zone: ExsZone,
        sample: u32,
    }
    let mut zones = Vec::new();
    let mut samples: Vec<String> = Vec::new();
    let mut at = 0;
    while at + CHUNK_HEADER <= bytes.len() {
        let c = &bytes[at..];
        if c[0] != 0x01 || &c[16..20] != b"TBOS" {
            return None; // (big-endian "SOBT" files and anything else)
        }
        let size = u32_at(c, 4) as usize;
        if size > bytes.len() - at - CHUNK_HEADER {
            return None;
        }
        let d = &c[CHUNK_HEADER..];
        let ty = c[3];
        if ty == 1 && size >= 0x60 {
            let mut z = RawZone { zone: ExsZone::default(), sample: 0 };
            z.zone.root_key = (d[1] & 0x7F) as i32;
            z.zone.fine_tune = d[2] as i8 as i32;
            z.zone.low_key = (d[6] & 0x7F) as i32;
            z.zone.high_key = (d[7] & 0x7F) as i32;
            z.zone.low_velocity = (d[9] & 0x7F) as i32;
            z.zone.high_velocity = (d[10] & 0x7F) as i32;
            z.sample = u32_at(d, 0x5C);
            zones.push(z);
        } else if ty == 3 {
            let mut n = 0;
            while n < 64 && c[20 + n] != 0 {
                n += 1;
            }
            samples.push(String::from_utf8_lossy(&c[20..20 + n]).into_owned());
        }
        at += CHUNK_HEADER + size;
    }
    if at != bytes.len() {
        return None;
    }
    let mut out = Vec::new();
    for z in zones {
        if (z.sample as usize) < samples.len() && !samples[z.sample as usize].is_empty() {
            let mut zone = z.zone;
            zone.sample = samples[z.sample as usize].clone();
            out.push(zone);
        }
    }
    Some(out)
}

pub fn key_root_of(name: &str) -> i32 {
    if name.is_empty() {
        return -1;
    }
    const NATURALS: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // A B C D E F G
    let letter = name.as_bytes()[0].to_ascii_uppercase() as char;
    if !('A'..='G').contains(&letter) {
        return -1;
    }
    let mut root = NATURALS[(letter as u8 - b'A') as usize];
    for c in name[1..].chars() {
        if c == '#' {
            root += 1;
        } else if c == 'b' {
            root -= 1;
        } else {
            break;
        }
    }
    ((root % 12) + 12) % 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_roots() {
        assert_eq!(key_root_of("C"), 0);
        assert_eq!(key_root_of("F#"), 6);
        assert_eq!(key_root_of("Bb"), 10);
        assert_eq!(key_root_of("A"), 9);
        assert_eq!(key_root_of(""), -1);
        assert_eq!(key_root_of("H"), -1);
    }

    #[test]
    fn xml_plist() {
        let text = br#"<?xml version="1.0"?><plist><dict><key>SongKey</key><string>Dm</string><key>SampleRate</key><integer>48000</integer><key>Flag</key><true/></dict><data>AAEC</data></plist>"#;
        let p = read_plist(text).unwrap();
        assert_eq!(p.value("SongKey"), "Dm");
        assert_eq!(p.value("SampleRate"), "48000");
        assert_eq!(p.value("Flag"), "true");
        assert_eq!(p.data, vec![vec![0, 1, 2]]);
    }

    #[test]
    fn binary_plist() {
        // bplist00: one string object "hi", top = dictionary {"k": "hi"}
        let mut b: Vec<u8> = b"bplist00".to_vec();
        // object 0: dict, 1 pair
        let dict_at = b.len();
        b.push(0xD1);
        b.push(1); // key ref
        b.push(2); // value ref
        // object 1: string "k"
        b.push(0x51);
        b.push(b'k');
        // object 2: string "hi"
        b.push(0x52);
        b.extend_from_slice(b"hi");
        let table = b.len();
        for off in [dict_at, dict_at + 3, dict_at + 5] {
            b.push(off as u8);
        }
        let t = b.len();
        // trailer: 6 unused, offset size, ref size, count, top, table
        b.extend_from_slice(&[0; 6]);
        b.push(1); // offset size
        b.push(1); // ref size
        b.extend_from_slice(&3u64.to_be_bytes()); // count
        b.extend_from_slice(&0u64.to_be_bytes()); // top
        b.extend_from_slice(&(table as u64).to_be_bytes());
        let _ = t;
        let p = read_plist(&b).unwrap();
        assert_eq!(p.value("k"), "hi");
    }

    #[test]
    fn exs_zones() {
        let mut b: Vec<u8> = Vec::new();
        // zone chunk (type 1)
        let mut zone = vec![0u8; 84];
        zone[0] = 0x01;
        zone[3] = 1;
        zone[16..20].copy_from_slice(b"TBOS");
        let size = 0x60u32;
        zone[4..8].copy_from_slice(&size.to_le_bytes());
        let mut zdata = vec![0u8; 0x60];
        zdata[1] = 60;
        zdata[2] = (-5i8) as u8;
        zdata[6] = 10;
        zdata[7] = 80;
        zdata[9] = 1;
        zdata[10] = 100;
        zdata[0x5C..0x60].copy_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&zone);
        b.extend_from_slice(&zdata);
        // sample chunk (type 3)
        let mut sc = vec![0u8; 84];
        sc[0] = 0x01;
        sc[3] = 3;
        sc[16..20].copy_from_slice(b"TBOS");
        sc[20..26].copy_from_slice(b"Piano\0");
        b.extend_from_slice(&sc);
        let zones = read_exs(&b).unwrap();
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].sample, "Piano");
        assert_eq!(zones[0].root_key, 60);
        assert_eq!(zones[0].fine_tune, -5);
        assert_eq!(zones[0].low_key, 10);
        assert_eq!(zones[0].high_key, 80);
        assert_eq!(zones[0].low_velocity, 1);
        assert_eq!(zones[0].high_velocity, 100);
    }

    fn song_of(records: &[( [u8;4], u16, u32, u32, Vec<u8> )]) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        for (tag, class_id, idx, ordinal, payload) in records {
            let mut h = vec![0u8; RECORD_HEADER];
            h[0..4].copy_from_slice(tag);
            h[6..8].copy_from_slice(&class_id.to_le_bytes());
            h[8..12].copy_from_slice(&idx.to_le_bytes());
            h[12..16].copy_from_slice(&ordinal.to_le_bytes());
            h[0x1C..0x20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            body.extend_from_slice(&h);
            body.extend_from_slice(payload);
        }
        let mut out = vec![0u8; ROOT_HEADER];
        out[0..4].copy_from_slice(&MAGIC);
        out[4] = 0xAF;
        out[5] = 0x06;
        out[0x10..0x14].copy_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn song_header_tempo_and_signature() {
        let mut gnos = vec![0u8; 0x3AA - RECORD_HEADER];
        gnos[0x3A6 - RECORD_HEADER..0x3AA - RECORD_HEADER].copy_from_slice(&1280000u32.to_le_bytes());
        gnos[0x11E..0x120].copy_from_slice(&(48000u16 - 15660).to_le_bytes());
        let song = song_of(&[( *b"gnoS", 0, 0, 0, gnos )]);
        assert!(is_song_data(&song));
        let p = parse_song(&song).unwrap();
        assert!((p.bpm - 128.0).abs() < 1e-9);
        assert_eq!(p.sample_rate, 48000.0);
        assert_eq!(p.version, "af06");
    }

    #[test]
    fn song_from_project_data_raw_and_plist() {
        let song = song_of(&[]);
        assert_eq!(song_from_project_data(&song).unwrap(), song);
        // wrapped in an XML plist as a data object (base64)
        let mut b64 = String::new();
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut i = 0;
        while i < song.len() {
            let a = song[i] as u32;
            let b = song.get(i + 1).copied().unwrap_or(0) as u32;
            let c = song.get(i + 2).copied().unwrap_or(0) as u32;
            let n = (a << 16) | (b << 8) | c;
            b64.push(T[(n >> 18) as usize & 63] as char);
            b64.push(T[(n >> 12) as usize & 63] as char);
            b64.push(if i + 1 < song.len() { T[(n >> 6) as usize & 63] as char } else { '=' });
            b64.push(if i + 2 < song.len() { T[n as usize & 63] as char } else { '=' });
            i += 3;
        }
        let plist = format!("<plist><dict></dict><data>{b64}</data></plist>");
        assert_eq!(song_from_project_data(plist.as_bytes()).unwrap(), song);
    }

    #[test]
    fn metadata_applied() {
        let plist = br#"<plist><dict>
            <key>com_apple_garageband_metadata_songTitle</key><string>My Song</string>
            <key>SongSignatureNumerator</key><integer>6</integer>
            <key>SongSignatureDenominator</key><integer>8</integer>
            <key>SampleRate</key><real>44100</real>
            <key>SongKey</key><string>F#</string>
            <key>SongGenderKey</key><string>Minor</string>
        </dict></plist>"#;
        let mut p = Project::default();
        apply_metadata(plist, &mut p);
        assert_eq!(p.title, "My Song");
        assert_eq!((p.numerator, p.denominator), (6, 8));
        assert_eq!(p.sample_rate, 44100.0);
        assert_eq!(p.key_root, 6);
        assert!(p.key_minor);
    }
}

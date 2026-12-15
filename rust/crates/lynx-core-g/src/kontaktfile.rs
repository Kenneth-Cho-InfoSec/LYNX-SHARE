//! Kontakt instruments (.nki) that are not encrypted. Port of `core/KontaktFile.{h,cpp}`: Kontakt 1/1.5 and
//! 2..4.1 zlib-XML, Kontakt 4.2 FastLZ binary, and the NI container ("hsin") of 4.2.2..8 — detection, the
//! protected-library refusal, FastLZ decoding, K2 sample-path decoding, and the neutral-program combining
//! rules. Protected (encrypted/licensed) instruments are recognised and refused, never decrypted.
//! zlib inflation is `lynx-formats::inflate`. Malformed input never panics.

use std::collections::{BTreeMap, HashSet};

use crate::samplerimport::{existing_path_ignoring_case, file_name_of, Access, Group, Program, Report, Zone};

const MAX_PRESET: usize = 64 << 20;
const PROTECTED_MSG: &str = "This Kontakt instrument belongs to a protected (encrypted) library. LYNX SHARE does not open protected libraries; load Kontakt as a plugin to play it.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Unknown, Kontakt1, Kontakt2, Kontakt42, Container, Monolith }

fn u32le(b: &[u8], o: usize) -> u32 { if o + 4 <= b.len() { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) } else { 0 } }
fn swap32(v: u32) -> u32 { v.swap_bytes() }

pub fn detect(d: &[u8]) -> Kind {
    if d.len() >= 16 && &d[12..16] == b"hsin" { return Kind::Container; }
    if d.len() < 16 { return Kind::Unknown; }
    if &d[0..16] == b"/\\ NI FC MTD  /\\" { return Kind::Monolith; }
    let m = u32le(d, 0);
    if matches!(m, 0xB36E_E55E | 0x5EE5_6EB3 | 0xA4D6_E55A | 0x5AE5_D6A4) { return Kind::Kontakt1; }
    if matches!(m, 0x7FA8_9012 | 0x1290_A87F | 0xAB85_EF01 | 0x01EF_85AB) {
        let be = m == 0x1290_A87F || m == 0x01EF_85AB;
        let at4 = if be { swap32(u32le(d, 4)) } else { u32le(d, 4) };
        if at4 == 0x24 { return Kind::Kontakt1; }
        let v = if be { (d[8] as u16) << 8 | d[9] as u16 } else { d[8] as u16 | (d[9] as u16) << 8 };
        return if v == 0x110 { Kind::Kontakt42 } else { Kind::Kontakt2 };
    }
    Kind::Unknown
}

// ------------------------------------------------------------------------------------------------ FastLZ
pub fn fastlz_decode(input: &[u8], max_size: usize) -> Option<Vec<u8>> {
    if input.is_empty() { return Some(Vec::new()); }
    let level = (input[0] >> 5) as i32 + 1;
    if level != 1 && level != 2 { return None; }
    let mut out: Vec<u8> = Vec::new();
    let mut ip = 0usize;
    let mut ctrl = (input[ip] & 31) as u32; ip += 1;
    loop {
        if ctrl < 32 {
            let run = ctrl as usize + 1;
            if ip + run > input.len() || out.len() + run > max_size { return None; }
            out.extend_from_slice(&input[ip..ip + run]);
            ip += run;
        } else {
            let mut len = (ctrl >> 5) as usize;
            let mut back = ((ctrl & 31) as usize) << 8;
            if len == 7 {
                if level == 1 {
                    if ip >= input.len() { return None; }
                    len += input[ip] as usize; ip += 1;
                } else {
                    loop {
                        if ip >= input.len() { return None; }
                        let b = input[ip]; ip += 1;
                        len += b as usize;
                        if b != 255 { break; }
                    }
                }
            }
            len += 2;
            if ip >= input.len() { return None; }
            let lo = input[ip] as usize; ip += 1;
            back += lo;
            if level == 2 && lo == 255 && (ctrl & 31) == 31 {
                if ip + 2 > input.len() { return None; }
                back = 8191 + (((input[ip] as usize) << 8) | input[ip + 1] as usize);
                ip += 2;
            }
            back += 1;
            if back > out.len() || out.len() + len > max_size { return None; }
            let from = out.len() - back;
            for k in 0..len { let v = out[from + k]; out.push(v); }
        }
        if ip >= input.len() { break; }
        ctrl = input[ip] as u32; ip += 1;
    }
    Some(out)
}

// ------------------------------------------------------------------------------------------------ K2 paths
pub fn decode_k2_path(e: &str, library: &mut Option<bool>) -> String {
    if let Some(l) = library { *l = false; }
    if e.is_empty() { return String::new(); }
    let b = e.as_bytes();
    let mut out = String::new();
    if b[0] != b'@' {
        out = e.to_string();
    } else {
        let mut i = 1usize;
        let counted = |i: &mut usize| -> Option<String> {
            if *i + 3 > e.len() { return None; }
            let len: usize = e[*i..*i + 3].parse().ok()?;
            *i += 3;
            if *i + len > e.len() { return None; }
            let s = e[*i..*i + len].to_string();
            *i += len;
            Some(s)
        };
        loop {
            if i >= e.len() { return String::new(); }
            let t = b[i] as char; i += 1;
            match t {
                'v' => {
                    let Some(name) = counted(&mut i) else { return String::new() };
                    out.push_str(if name.contains(':') { "" } else { "/" });
                    out.push_str(&name); out.push('/');
                }
                'd' => { let Some(name) = counted(&mut i) else { return String::new() }; out.push_str(&name); out.push('/'); }
                'b' => out.push_str("../"),
                'm' => { if let Some(l) = library { *l = true; } return String::new(); }
                'F' | 'f' => {
                    let fixed = if t == 'F' { 11 } else { 6 };
                    if i + fixed > e.len() { return String::new(); }
                    out.push_str(&e[i + fixed..]);
                    break;
                }
                _ => return String::new(),
            }
        }
    }
    // %XXXX escapes (a UTF-8 char, as 4 hex digits), backslashes -> slashes
    let bytes = out.as_bytes();
    let mut decoded = String::new();
    let mut k = 0usize;
    while k < out.len() {
        if bytes[k] == b'%' && k + 5 <= out.len() {
            if let Ok(c) = u32::from_str_radix(&out[k + 1..k + 5], 16) {
                if let Some(ch) = char::from_u32(c) { decoded.push(ch); k += 5; continue; }
            }
        }
        let ch_len = utf8_len(bytes[k]);
        let end = (k + ch_len).min(out.len());
        let ch = &out[k..end];
        decoded.push_str(if ch == "\\" { "/" } else { ch });
        k = end.max(k + 1);
    }
    decoded
}
fn utf8_len(b: u8) -> usize { if b < 0x80 { 1 } else if b >> 5 == 0b110 { 2 } else if b >> 4 == 0b1110 { 3 } else if b >> 3 == 0b11110 { 4 } else { 1 } }

// ------------------------------------------------------------------------------------------------ neutral instrument
#[derive(Clone, Default)]
struct KEnvelope { has: bool, attack: f64, hold: f64, decay: f64, sustain: f64, release: f64 }
#[derive(Clone)]
struct KGroup {
    volume: f64, pan: f64, tune: f64, key_tracking: bool, release_trigger: bool, muted: bool,
    sequencer_only: bool, reverse: bool, voice_group: i32, round_robin: i32,
    switch_low: i32, switch_high: i32, unknown_switch: bool, filter: bool, env: KEnvelope,
}
impl Default for KGroup {
    fn default() -> Self {
        Self { volume: 1.0, pan: 0.0, tune: 1.0, key_tracking: true, release_trigger: false, muted: false,
               sequencer_only: false, reverse: false, voice_group: -1, round_robin: 0,
               switch_low: -1, switch_high: -1, unknown_switch: false, filter: false, env: KEnvelope::default() }
    }
}
#[derive(Clone)]
struct KZone {
    group: i32, low_key: f64, high_key: f64, low_vel: f64, high_vel: f64, root: f64,
    volume: f64, pan: f64, tune: f64, start: i64, custom_end: bool, path: String, library_path: bool,
    loop_mode: i32, alternating: bool, loop_start: i64, loop_length: i64,
}
impl Default for KZone {
    fn default() -> Self {
        Self { group: 0, low_key: 0.0, high_key: 127.0, low_vel: 1.0, high_vel: 127.0, root: 60.0,
               volume: 1.0, pan: 0.0, tune: 1.0, start: 0, custom_end: false, path: String::new(), library_path: false,
               loop_mode: 0, alternating: false, loop_start: 0, loop_length: 0 }
    }
}
#[derive(Clone, Default)]
struct KProgram {
    name: String, volume: f64, pan: f64, tune: f64, transpose: i32, default_switch: i32,
    scripts: bool, envelopes_unread: bool, groups: Vec<KGroup>, zones: Vec<KZone>,
}

fn folder_of(path: &str) -> String { match path.rfind(['\\', '/']) { Some(i) => path[..i].to_string(), None => String::new() } }
fn join(folder: &str, rest: &str, sep: char) -> String {
    if folder.is_empty() { return rest.to_string(); }
    let r: String = rest.chars().map(|c| if c == '/' || c == '\\' { sep } else { c }).collect();
    format!("{folder}{sep}{r}")
}
fn normalised(path: &str, sep: char) -> String {
    let absolute = path.starts_with('/') || path.starts_with('\\');
    let mut parts: Vec<String> = Vec::new();
    for part in path.split(['/', '\\']) {
        if part == ".." {
            if !parts.is_empty() && parts.last().unwrap() != ".." { parts.pop(); }
            else if !absolute { parts.push("..".into()); }
        } else if !part.is_empty() && part != "." { parts.push(part.to_string()); }
    }
    let mut out = if absolute { sep.to_string() } else { String::new() };
    for (i, p) in parts.iter().enumerate() { if i > 0 { out.push(sep); } out.push_str(p); }
    out
}
fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    (!p.is_empty() && (b[0] == b'/' || b[0] == b'\\')) || (p.len() > 2 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\'))
}
fn resolve_sample(stored: &str, instrument_file: &str, a: &dyn Access) -> String {
    if stored.is_empty() { return String::new(); }
    let sep = a.separator();
    let folder = folder_of(instrument_file);
    let name = file_name_of(stored);
    let exists = |p: &str| -> bool { !p.is_empty() && a.exists(p) };
    if is_absolute(stored) {
        let local: String = stored.chars().map(|c| if c == '/' || c == '\\' { sep } else { c }).collect();
        if exists(&local) { return local; }
        let parts: Vec<String> = stored.split(['/', '\\']).filter(|p| !p.is_empty()).map(|p| p.to_string()).collect();
        let mut tail = String::new();
        for k in 0..parts.len().min(4) {
            let part = &parts[parts.len() - 1 - k];
            tail = if tail.is_empty() { part.clone() } else { format!("{part}/{tail}") };
            let p = join(&folder, &tail, sep);
            if exists(&p) { return p; }
        }
    } else {
        let p = normalised(&join(&folder, stored, sep), sep);
        if exists(&p) { return p; }
        if sep == '/' {
            let q = existing_path_ignoring_case(&p);
            if exists(&q) { return q; }
        }
    }
    let p = join(&folder, &name, sep);
    if exists(&p) { return p; }
    let p = a.find_below(&folder, &name);
    if exists(&p) { return p; }
    let up = folder_of(&folder);
    if !up.is_empty() {
        let p = a.find_below(&up, &name);
        if exists(&p) { return p; }
    }
    String::new()
}
fn semitones_of(ratio: f64) -> f64 { if ratio > 0.0 { 12.0 * ratio.log2() } else { 0.0 } }

fn to_program(k: &KProgram, path: &str, a: &dyn Access, report: &mut Report) -> Option<Program> {
    let mut program = Program::default();
    program.name = if k.name.is_empty() {
        let f = file_name_of(path);
        match f.rfind('.') { Some(d) => f[..d].to_string(), None => f }
    } else { k.name.clone() };
    report.name = program.name.clone();
    let (mut missing, mut library, mut muted, mut sequencer, mut ends, mut holds, mut filters, mut reversed, mut unknown_switch) =
        (0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32, 0i32);
    let (mut cycle, mut random) = (false, false);
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for z in &k.zones {
        if z.group < 0 || z.group as usize >= k.groups.len() { continue; }
        let g = &k.groups[z.group as usize];
        if g.muted { muted += 1; continue; }
        if g.sequencer_only { sequencer += 1; continue; }
        if z.library_path { library += 1; continue; }
        if z.path.is_empty() { continue; }
        let resolved = found.entry(z.path.clone()).or_insert_with(|| resolve_sample(&z.path, path, a)).clone();
        if resolved.is_empty() { missing += 1; continue; }
        let mut o = Zone::default();
        o.path = resolved.clone();
        o.name = file_name_of(&resolved);
        o.low_key = (z.low_key as i32).clamp(0, 127);
        o.high_key = (z.high_key as i32).clamp(o.low_key, 127);
        o.low_vel = (z.low_vel as i32).clamp(0, 127);
        o.high_vel = (z.high_vel as i32).clamp(o.low_vel, 127);
        o.root = (z.root as i32).clamp(0, 127);
        let level = z.volume * g.volume * k.volume;
        o.gain_db = if level > 0.0 { (20.0 * level.log10()).max(-150.0) } else { -150.0 };
        o.pan = (z.pan + g.pan + k.pan).clamp(-1.0, 1.0);
        let cents = ((semitones_of(z.tune * g.tune * k.tune) + k.transpose as f64) * 100.0).round() as i32;
        o.coarse = cents / 100; o.fine = cents % 100;
        o.key_track = if g.key_tracking { 100 } else { 0 };
        o.offset = z.start.max(0);
        if z.custom_end { ends += 1; }
        if g.reverse { reversed += 1; }
        if g.filter { filters += 1; }
        if g.voice_group >= 1 { o.exclusive_group = g.voice_group.min(255); }
        if z.loop_mode == 3 { o.loop_mode = 1; }
        else if (z.loop_mode == 1 || z.loop_mode == 2) && z.loop_length > 1 {
            o.loop_mode = if z.loop_mode == 2 { 3 } else if z.alternating { 4 } else { 2 };
            o.loop_start = z.loop_start.max(0);
            o.loop_end = o.loop_start + z.loop_length;
        }
        if g.env.has {
            o.attack = g.env.attack; o.decay = g.env.decay;
            o.sustain = g.env.sustain.clamp(0.0, 1.0); o.release = g.env.release;
            if g.env.hold > 0.002 { holds += 1; }
        }
        if g.round_robin != 0 {
            o.alt_group = if g.round_robin == 2 { 2 } else { 1 };
            if g.round_robin == 2 { random = true; } else { cycle = true; }
        }
        if g.release_trigger { o.trigger = 1; o.loop_mode = 0; o.loop_start = 0; o.loop_end = 0; o.exclusive_group = 0; }
        if g.switch_low >= 0 {
            o.switch_low = g.switch_low;
            o.switch_high = g.switch_low.max(g.switch_high);
            o.switch_default = k.default_switch;
        }
        if g.unknown_switch { unknown_switch += 1; }
        program.zones.push(o);
    }
    if cycle { program.groups.push(Group { index: 1, mode: 1 }); }
    if random { program.groups.push(Group { index: 2, mode: 2 }); }
    report.missing_samples = missing;
    let s = &mut report.skipped;
    if k.scripts { s.push("the instrument's scripts: only its samples and their mapping were imported".into()); }
    if missing > 0 { s.push(format!("{missing} zone(s) whose sample was not found next to the instrument or below its folder")); }
    if library > 0 { s.push(format!("{library} zone(s) whose samples live inside a Kontakt library container (NKX)")); }
    if muted > 0 { s.push(format!("{muted} zone(s) of muted groups")); }
    if sequencer > 0 { s.push(format!("{sequencer} zone(s) of groups the slice sequencer plays")); }
    if unknown_switch > 0 { s.push(format!("{unknown_switch} zone(s) of key-switched groups whose switch keys are not stored readably (they play on every note)")); }
    if ends > 0 { s.push(format!("{ends} zone(s) with a sample end before the file's end (DirectWave plays to the end)")); }
    if holds > 0 { s.push(format!("the envelope hold of {holds} zone(s)")); }
    if reversed > 0 { s.push(format!("{reversed} zone(s) of reversed groups")); }
    if filters > 0 { s.push(format!("the group filters and insert effects of {filters} zone(s)")); }
    if k.envelopes_unread { s.push("the groups' envelopes (binary Kontakt instruments: DirectWave's default envelope plays)".into()); }
    s.push("not converted: LFOs and the other modulators, crossfades, Kontakt's own effects".into());
    if program.zones.is_empty() {
        report.error = if k.zones.is_empty() {
            "The Kontakt instrument holds no zone (an instrument that is only a script).".into()
        } else if missing > 0 {
            "None of the instrument's samples was found next to it or below its folder.".into()
        } else { "No zone of this Kontakt instrument could be imported.".into() };
        return None;
    }
    report.zones = program.zones.len() as i32;
    Some(program)
}

// ------------------------------------------------------------------------------------------------ minimal XML
#[derive(Debug, Default)]
struct Xml { name: String, attrs: Vec<(String, String)>, children: Vec<Xml>, text: String }
impl Xml {
    fn attr(&self, k: &str) -> String { self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default() }
    fn child(&self, k: &str) -> Option<&Xml> { self.children.iter().find(|c| c.name == k) }
    fn children_named<'a>(&'a self, k: &str) -> Vec<&'a Xml> { self.children.iter().filter(|c| c.name == k).collect() }
    fn find_rec(&self, k: &str) -> Option<&Xml> {
        if self.name == k { return Some(self); }
        self.children.iter().find_map(|c| c.find_rec(k))
    }
}
fn parse_xml(text: &str) -> Option<Xml> {
    let b = text.as_bytes();
    let mut pos = 0usize;
    fn skip_ws(b: &[u8], p: &mut usize) { while *p < b.len() && (b[*p] as char).is_whitespace() { *p += 1; } }
    fn parse_elem(b: &[u8], p: &mut usize, depth: i32) -> Option<Xml> {
        if depth > 64 { return None; }
        skip_ws(b, p);
        if *p >= b.len() || b[*p] != b'<' { return None; }
        *p += 1;
        if *p < b.len() && (b[*p] == b'?' || b[*p] == b'!') {
            // <?...?> or <!...> (skip to '>' — comments/doctype with '>' inside are not expected in NKI XML)
            while *p < b.len() && b[*p] != b'>' { *p += 1; }
            if *p < b.len() { *p += 1; }
            return parse_elem(b, p, depth + 1);
        }
        let start = *p;
        while *p < b.len() && !matches!(b[*p], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') { *p += 1; }
        let mut el = Xml { name: String::from_utf8_lossy(&b[start..*p]).into_owned(), ..Default::default() };
        loop {
            skip_ws(b, p);
            if *p >= b.len() { return None; }
            if b[*p] == b'/' && *p + 1 < b.len() && b[*p + 1] == b'>' { *p += 2; return Some(el); }
            if b[*p] == b'>' { *p += 1; break; }
            let astart = *p;
            while *p < b.len() && !matches!(b[*p], b'=' | b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') { *p += 1; }
            let aname = String::from_utf8_lossy(&b[astart..*p]).into_owned();
            skip_ws(b, p);
            let mut aval = String::new();
            if *p < b.len() && b[*p] == b'=' {
                *p += 1; skip_ws(b, p);
                if *p < b.len() && (b[*p] == b'"' || b[*p] == b'\'') {
                    let q = b[*p]; *p += 1;
                    let vstart = *p;
                    while *p < b.len() && b[*p] != q { *p += 1; }
                    aval = xml_unescape(&String::from_utf8_lossy(&b[vstart..*p]));
                    if *p < b.len() { *p += 1; }
                }
            }
            if !aname.is_empty() { el.attrs.push((aname, aval)); }
        }
        loop {
            if *p >= b.len() { return Some(el); }
            if b[*p] == b'<' {
                if *p + 1 < b.len() && b[*p + 1] == b'/' {
                    while *p < b.len() && b[*p] != b'>' { *p += 1; }
                    if *p < b.len() { *p += 1; }
                    return Some(el);
                }
                // comment / CDATA / PI inside content
                if *p + 3 < b.len() && &b[*p..*p + 4] == b"<!--" {
                    while *p + 2 < b.len() && &b[*p..*p + 3] != b"-->" { *p += 1; }
                    *p = (*p + 3).min(b.len());
                    continue;
                }
                if let Some(kid) = parse_elem(b, p, depth + 1) { el.children.push(kid); }
                else { return Some(el); }
            } else {
                let tstart = *p;
                while *p < b.len() && b[*p] != b'<' { *p += 1; }
                el.text.push_str(&xml_unescape(&String::from_utf8_lossy(&b[tstart..*p])));
            }
        }
    }
    skip_ws(b, &mut pos);
    parse_elem(b, &mut pos, 0)
}
fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let semi = rest[i..].find(';');
        match semi {
            Some(j) => {
                let ent = &rest[i + 1..i + j];
                let ch: Option<String> = match ent {
                    "amp" => Some("&".into()), "lt" => Some("<".into()), "gt" => Some(">".into()),
                    "quot" => Some("\"".into()), "apos" => Some("'".into()),
                    _ => {
                        let n = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                            u32::from_str_radix(hex, 16).ok()
                        } else if let Some(dec) = ent.strip_prefix('#') { dec.parse().ok() } else { None };
                        n.and_then(char::from_u32).map(|c| c.to_string())
                    }
                };
                match ch { Some(c) => out.push_str(&c), None => out.push_str(&rest[i..=i + j]) }
                rest = &rest[i + j + 1..];
            }
            None => { out.push_str(&rest[i..]); break; }
        }
    }
    out.push_str(rest);
    out
}

fn xml_values(e: &Xml) -> BTreeMap<String, String> {
    let holder = e.child("Parameters").unwrap_or(e);
    let mut out = BTreeMap::new();
    for v in holder.children_named("V") { out.insert(v.attr("name"), v.attr("value")); }
    out
}
fn num(m: &BTreeMap<String, String>, key: &str, fallback: f64) -> f64 {
    match m.get(key) { Some(s) if !s.is_empty() => s.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(fallback), _ => fallback }
}
fn yes(m: &BTreeMap<String, String>, key: &str) -> bool {
    matches!(m.get(key).map(|s| s.as_str()), Some("yes" | "true" | "1"))
}
fn xstr<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str { m.get(key).map(|s| s.as_str()).unwrap_or("") }

fn envelope_of(group: &Xml, k2: bool) -> KEnvelope {
    let mut env = KEnvelope::default();
    for list in group.children_named("IntModulators") {
        for modu in list.children_named(if k2 { "K2_IntMod" } else { "NiSS_IntMod" }) {
            let mv = xml_values(modu);
            if yes(&mv, "bypass") { continue; }
            let mut target = xstr(&mv, "target").to_string();
            let mut intensity = num(&mv, "intensity", 0.0);
            if k2 {
                if let Some(targets) = modu.child("Targets") {
                    if let Some(t) = targets.child("Target") {
                        let tv = xml_values(t);
                        target = xstr(&tv, "target").to_string();
                        intensity = num(&tv, "intensity", 0.0);
                    }
                }
            }
            if target != "volume" || intensity == 0.0 { continue; }
            let Some(e) = modu.child("Envelope") else { continue };
            let typ = e.attr("type");
            let ev = xml_values(e);
            env.has = true;
            if typ == "dbd" {
                let d1 = num(&ev, "decay1", 0.0); let br = num(&ev, "break", 0.0); let d2 = num(&ev, "decay2", 0.0);
                env.attack = 0.0;
                env.decay = (if br == 0.0 { d1 } else { d1 + d2 }) / 1000.0;
                env.sustain = 0.0;
                env.release = env.decay;
            } else {
                env.attack = num(&ev, "attack", 0.0) / 1000.0;
                env.hold = num(&ev, "hold", 0.0) / 1000.0;
                env.decay = num(&ev, "decay", 0.0) / 1000.0;
                if typ == "ahd" { env.sustain = 0.0; env.release = env.decay; }
                else { env.sustain = num(&ev, "sustain", 1.0); env.release = num(&ev, "release", 0.0) / 1000.0; }
            }
            return env;
        }
    }
    env
}

fn read_xml(text: &str, k2: bool, report: &mut Report) -> Option<KProgram> {
    let doc = parse_xml(text);
    let Some(doc) = doc else {
        report.error = "The Kontakt instrument's XML could not be read.".into();
        return None;
    };
    let want = if k2 { "K2_Program" } else { "NiSS_Program" };
    let Some(prog) = doc.find_rec(want) else {
        report.error = "The file holds no Kontakt instrument (a multi, .nkm, is not imported).".into();
        return None;
    };
    let prog = prog.clone();
    let mut k = KProgram::default();
    k.name = prog.attr("name");
    let pv = xml_values(&prog);
    k.volume = num(&pv, if k2 { "volume" } else { "masterVolume" }, num(&pv, "volume", 1.0));
    let pan_raw = num(&pv, if k2 { "pan" } else { "masterPan" }, num(&pv, "pan", if k2 { 0.0 } else { 0.5 }));
    k.pan = if k2 { pan_raw } else { (pan_raw - 0.5) / 0.5 };
    let ver: f64 = prog.attr("version").parse().unwrap_or(0.0);
    let octaves = k2 && ver >= 0.8 - 1e-9;
    let prog_tune = num(&pv, if k2 { "tune" } else { "masterTune" }, num(&pv, "tune", if octaves { 0.0 } else { 1.0 }));
    k.tune = if octaves { 2f64.powf(prog_tune) } else { prog_tune };
    k.transpose = num(&pv, "transpose", 0.0).round() as i32;
    let ks = num(&pv, "defaultKeyKeySwitch", -1.0).round() as i32;
    k.default_switch = if (0..=127).contains(&ks) { ks } else { -1 };
    if let Some(scripts) = prog.child("Scripts") { if !scripts.children.is_empty() { k.scripts = true; } }

    let mut group_at: BTreeMap<i32, usize> = BTreeMap::new();
    if let Some(groups) = prog.child("Groups") {
        for g in groups.children_named(if k2 { "K2_Group" } else { "NiSS_Group" }) {
            let mut kg = KGroup::default();
            let gv = xml_values(g);
            kg.volume = num(&gv, "volume", 1.0);
            let gp = num(&gv, "pan", if k2 { 0.0 } else { 0.5 });
            kg.pan = if k2 { gp } else { (gp - 0.5) / 0.5 };
            let gt = num(&gv, "tune", if octaves { 0.0 } else { 1.0 });
            kg.tune = if octaves { 2f64.powf(gt) } else { gt };
            kg.key_tracking = xstr(&gv, "keyTracking").is_empty() || yes(&gv, "keyTracking");
            kg.reverse = yes(&gv, "reverse");
            kg.release_trigger = yes(&gv, "releaseTrigger");
            kg.voice_group = num(&gv, "voiceGroup", -1.0).round() as i32;
            kg.muted = yes(&gv, if k2 { "muted" } else { "m_bMuted" }) || yes(&gv, "muted");
            for holder in g.children_named("GroupStart") {
                for sc in holder.children_named("StartCriteria") {
                    let sv = xml_values(sc);
                    let mode = xstr(&sv, "mode");
                    if yes(&sv, "sequencerOnly") { kg.sequencer_only = true; }
                    if mode.starts_with("cycle") { kg.round_robin = if mode.contains("random") { 2 } else { 1 }; }
                    else if mode.contains("key") { kg.unknown_switch = true; }
                }
            }
            if let Some(f) = g.child("Filter") { if !yes(&xml_values(f), "bypass") { kg.filter = true; } }
            if let Some(fx) = g.child("GroupInsertFX") { if fx.find_rec("Filter").is_some() { kg.filter = true; } }
            kg.env = envelope_of(g, k2);
            let idx: i32 = g.attr("index").parse().unwrap_or(0);
            group_at.insert(idx, k.groups.len());
            k.groups.push(kg);
        }
    }
    if k.groups.is_empty() { k.groups.push(KGroup::default()); }
    if let Some(zones) = prog.child("Zones") {
        for z in zones.children_named(if k2 { "K2_Zone" } else { "NiSS_Zone" }) {
            let mut kz = KZone::default();
            let gi: i32 = z.attr("groupIdx").parse().unwrap_or(0);
            kz.group = group_at.get(&gi).copied().map(|v| v as i32).unwrap_or(if k.groups.len() == 1 { 0 } else { -1 });
            let zv = xml_values(z);
            kz.low_key = num(&zv, "lowKey", 0.0);
            kz.high_key = num(&zv, "highKey", 127.0);
            kz.low_vel = num(&zv, "lowVelocity", 1.0);
            kz.high_vel = num(&zv, "highVelocity", 127.0);
            kz.root = num(&zv, "rootKey", 60.0);
            kz.volume = num(&zv, "zoneVolume", 1.0);
            let zp = num(&zv, "zonePan", if k2 { 0.0 } else { 0.5 });
            kz.pan = if k2 { zp } else { (zp - 0.5) / 0.5 };
            kz.tune = num(&zv, "zoneTune", 1.0);
            kz.start = num(&zv, "sampleStart", 0.0) as i64;
            kz.custom_end = num(&zv, "sampleEnd", 0.0) != 0.0;
            if let Some(smp) = z.child("Sample") {
                let sv = xml_values(smp);
                let mut stored = String::new();
                for key in ["file_ex2", "file", "file_ex"] {
                    if stored.is_empty() { stored = xstr(&sv, key).to_string(); }
                }
                let mut lib = Some(false);
                kz.path = decode_k2_path(&stored, &mut lib);
                kz.library_path = lib.unwrap_or(false);
            }
            if let Some(loops) = z.child("Loops") {
                for l in loops.children_named("Loop") {
                    let lv = xml_values(l);
                    let mode = xstr(&lv, "mode");
                    if mode == "oneshot" { kz.loop_mode = 3; break; }
                    if mode != "until_end" && mode != "until_release" { continue; }
                    kz.loop_mode = if mode == "until_release" { 2 } else { 1 };
                    kz.loop_start = num(&lv, "loopStart", 0.0) as i64;
                    kz.loop_length = num(&lv, "loopLength", 0.0) as i64;
                    kz.alternating = yes(&lv, "alternatingLoop");
                    break;
                }
            }
            k.zones.push(kz);
        }
    }
    Some(k)
}

// ------------------------------------------------------------------------------------------------ binary preset
struct Cursor<'a> { p: &'a [u8], at: usize, ok: bool }
impl<'a> Cursor<'a> {
    fn new(p: &'a [u8]) -> Self { Self { p, at: 0, ok: true } }
    fn has(&self, k: usize) -> bool { self.ok && self.at <= self.p.len() && k <= self.p.len() - self.at }
    fn take(&mut self, k: usize) -> Option<&'a [u8]> {
        if !self.has(k) { self.ok = false; return None; }
        let q = &self.p[self.at..self.at + k];
        self.at += k;
        Some(q)
    }
    fn u8v(&mut self) -> u8 { self.take(1).map(|q| q[0]).unwrap_or(0) }
    fn u16v(&mut self) -> u16 { self.take(2).map(|q| u16::from_le_bytes(q.try_into().unwrap())).unwrap_or(0) }
    fn u32v(&mut self) -> u32 { self.take(4).map(|q| u32::from_le_bytes(q.try_into().unwrap())).unwrap_or(0) }
    fn s32(&mut self) -> i32 { self.u32v() as i32 }
    fn f32v(&mut self) -> f32 { f32::from_le_bytes(self.u32v().to_le_bytes()).let_finite() }
    fn f64v(&mut self) -> f64 { self.take(8).map(|q| f64::from_le_bytes(q.try_into().unwrap())).unwrap_or(0.0) }
    fn skip(&mut self, k: usize) { let _ = self.take(k); }
    fn left(&self) -> usize { if self.ok && self.at <= self.p.len() { self.p.len() - self.at } else { 0 } }
    fn utf16(&mut self) -> String {
        let count = self.u32v() as usize;
        if !self.ok || count > 100_000 || !self.has(count * 2) { self.ok = false; return String::new(); }
        let q: Vec<u8> = self.take(count * 2).unwrap().to_vec();
        let mut units: Vec<u16> = (0..count).map(|i| u16::from_le_bytes([q[2 * i], q[2 * i + 1]])).collect();
        // decode surrogate pairs, U+FFFC -> U+00FC (Kontakt 4's ü), "(null)" -> empty (as C++)
        let mut out = String::new();
        let mut i = 0usize;
        while i < units.len() {
            let mut c = units[i] as u32;
            if (0xD800..0xDC00).contains(&c) && i + 1 < units.len() {
                let lo = units[i + 1] as u32;
                if (0xDC00..0xE000).contains(&lo) { c = 0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00); i += 1; }
            }
            if c == 0xFFFC { c = 0xFC; }
            if let Some(ch) = char::from_u32(c) { out.push(ch); }
            i += 1;
        }
        let _ = &mut units;
        if out == "(null)" { String::new() } else { out }
    }
}
trait LetFinite { fn let_finite(self) -> f32; }
impl LetFinite for f32 { fn let_finite(self) -> f32 { if self.is_finite() { self } else { 0.0 } } }

#[derive(Clone, Copy)]
struct Obj<'a> { id: u16, body: &'a [u8] }
fn objects<'a>(p: &'a [u8], ok: &mut bool) -> Vec<Obj<'a>> {
    let mut out = Vec::new();
    let mut c = Cursor::new(p);
    while c.left() >= 6 && out.len() < 100_000 {
        let id = c.u16v();
        let size = c.u32v() as usize;
        let Some(body) = c.take(size) else { *ok = false; break };
        out.push(Obj { id, body });
    }
    out
}
struct Structured<'a> { version: i32, pub_data: &'a [u8], kids: &'a [u8], ok: bool }
fn structured<'a>(c: &mut Cursor<'a>) -> Structured<'a> {
    let flag = c.u8v();
    if !c.ok { return Structured { version: 0, pub_data: &[], kids: &[], ok: false }; }
    let p = c.p;
    if flag == 0 {
        let start = c.at;
        let sz = c.left();
        c.skip(sz);
        return Structured { version: 0, pub_data: &p[start..start + sz], kids: &[], ok: c.ok };
    }
    let version = c.u16v() as i32;
    let skip = c.u32v() as usize;
    c.skip(skip);
    let pub_size = c.u32v() as usize;
    let pub_at = c.at;
    c.skip(pub_size);
    let kids_size = c.u32v() as usize;
    let kids_at = c.at;
    c.skip(kids_size);
    Structured {
        version,
        pub_data: if pub_at + pub_size <= p.len() { &p[pub_at..pub_at + pub_size] } else { &[] },
        kids: if kids_at + kids_size <= p.len() { &p[kids_at..kids_at + kids_size] } else { &[] },
        ok: c.ok,
    }
}
fn structured_of<'a>(o: &Obj<'a>) -> Structured<'a> {
    let mut c = Cursor::new(o.body);
    structured(&mut c)
}

fn list_path(c: &mut Cursor, library: &mut bool) -> String {
    let segments = c.u32v();
    if segments > 1000 { c.ok = false; return String::new(); }
    let mut out = String::new();
    for _ in 0..segments {
        if !c.ok { break; }
        match c.u8v() {
            0 => {
                let d = c.take(2).map(|q| q.to_vec());
                match d { Some(ref q) if q.len() == 2 && q[0] != b' ' && q[0] != 0 => { out.push(q[0] as char); out.push_str(":/"); } _ => out.push('/'), }
            }
            1 => {
                let mut d = c.utf16();
                if d.is_empty() { out.push('/'); }
                else {
                    while matches!(d.chars().last(), Some(':' | '/' | '\\')) { d.pop(); }
                    out.push_str(&d); out.push_str(":/");
                }
            }
            2 => { out.push_str(&c.utf16()); out.push('/'); }
            3 => out.push_str("../"),
            4 => out.push_str(&c.utf16()),
            6 => {}
            8 => { let _ = c.utf16(); *library = true; }
            9 => { let _ = c.utf16(); }
            _ => { c.ok = false; }
        }
    }
    out
}
fn file_list(o: &Obj) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut c = Cursor::new(o.body);
    let mut path_list = |c: &mut Cursor, into: &mut Option<&mut Vec<(String, bool)>>| {
        let count = c.s32();
        for _ in 0..count.max(0).min(100_000) {
            if !c.ok { break; }
            let mut lib = false;
            let p = list_path(c, &mut lib);
            if let Some(v) = into.as_deref_mut() {
                if c.ok { v.push((p, lib)); }
            }
        }
    };
    if o.id == 0x4B {
        let version = c.u16v();
        if version == 3 {
            let count = c.s32();
            c.skip(8);
            let mut i = 0;
            while i + 1 < count && i < 100_000 && c.ok {
                let mut lib = false;
                let p = list_path(&mut c, &mut lib);
                if !c.ok { break; }
                out.push((p, lib));
                if c.left() >= 28 { c.skip(28); }
                i += 1;
            }
            return out;
        }
        if version != 2 { return out; }
    }
    path_list(&mut c, &mut None);
    path_list(&mut c, &mut Some(&mut out));
    out
}

fn read_group(c: &mut Cursor, g: &mut KGroup) {
    let s = structured(c);
    if !s.ok { c.ok = false; return; }
    {
        let mut p = Cursor::new(s.pub_data);
        let _name = p.utf16();
        g.volume = p.f32v() as f64;
        g.pan = p.f32v() as f64;
        g.tune = p.f32v() as f64;
        g.key_tracking = p.u8v() != 0;
        g.reverse = p.u8v() != 0;
        g.release_trigger = p.u8v() != 0;
        p.u8v(); p.s32(); p.u16v();
        g.voice_group = p.s32();
        p.s32();
        g.muted = p.u8v() != 0;
        if !p.ok { *g = KGroup::default(); return; }
    }
    let mut ok = true;
    for kid in objects(s.kids, &mut ok) {
        if kid.id == 0x38 {
            let mut sc = Cursor::new(kid.body);
            let count = sc.u8v() as i32;
            for _ in 0..count {
                if !sc.has(34) { break; }
                let e: Vec<u8> = sc.take(34).unwrap().to_vec();
                if (e[1] as u16 | (e[2] as u16) << 8) != 0x70 { break; }
                let mode = u32::from_le_bytes(e[3..7].try_into().unwrap());
                let lo = e[11] as i32 | (e[12] as i32) << 8;
                let hi = e[13] as i32 | (e[14] as i32) << 8;
                if mode == 3 || mode == 4 { g.round_robin = if mode == 4 { 2 } else { 1 }; }
                else if mode == 1 && lo <= 127 && hi <= 127 { g.switch_low = lo.min(hi); g.switch_high = lo.max(hi); }
                else if mode == 5 { g.sequencer_only = true; }
            }
        } else if kid.id == 0x25 { g.filter = true; }
    }
}

fn read_zone(c: &mut Cursor, z: &mut KZone, files: &[(String, bool)]) {
    let s = structured(c);
    if !s.ok { c.ok = false; return; }
    {
        let mut p = Cursor::new(s.pub_data);
        z.start = p.u32v() as i64;
        z.custom_end = p.u32v() != 0;
        p.u32v();
        z.low_vel = p.u16v() as f64;
        z.high_vel = p.u16v() as f64;
        z.low_key = p.u16v() as f64;
        z.high_key = p.u16v() as f64;
        p.skip(8);
        z.root = p.u16v() as f64;
        z.volume = p.f32v() as f64;
        z.pan = p.f32v() as f64;
        z.tune = p.f32v() as f64;
        if s.version >= 0x9A { p.skip(6); }
        if !p.ok || p.left() < 4 { return; }
        let file = p.s32();
        if file >= 0 && (file as usize) < files.len() {
            z.path = files[file as usize].0.clone();
            z.library_path = files[file as usize].1;
        }
    }
    let mut ok = true;
    for kid in objects(s.kids, &mut ok) {
        if kid.id == 0x39 {
            let mut l = Cursor::new(kid.body);
            let mask = l.u16v();
            for i in 0..8 {
                if mask & (1 << i) == 0 { continue; }
                if !l.ok { break; }
                if l.u16v() != 0x60 { break; }
                let mode = l.s32();
                let start = l.u32v() as i64;
                let length = l.u32v() as i64;
                l.u32v();
                let alt = l.u8v() != 0;
                l.f32v(); l.u32v();
                if l.left() > 0 { l.u8v(); }
                if !l.ok { break; }
                if mode == 3 { z.loop_mode = 3; break; }
                if mode == 1 || mode == 2 {
                    z.loop_mode = mode; z.loop_start = start; z.loop_length = length; z.alternating = alt;
                    break;
                }
            }
        }
    }
}

fn read_program_object(prog: &Obj, files: &[(String, bool)]) -> Option<KProgram> {
    let s = structured_of(prog);
    if !s.ok { return None; }
    let mut k = KProgram::default();
    k.volume = 1.0; k.tune = 1.0;
    k.envelopes_unread = true;
    {
        let mut p = Cursor::new(s.pub_data);
        k.name = p.utf16();
        p.f64v();
        let transpose = p.u8v();
        k.transpose = if transpose > 128 { transpose as i32 - 256 } else { transpose as i32 };
        k.volume = p.f32v() as f64;
        k.pan = p.f32v() as f64;
        k.tune = p.f32v() as f64;
        p.skip(4);
        let ks = p.u16v() as i32;
        k.default_switch = if ks <= 127 { ks } else { -1 };
        if !p.ok { return None; }
    }
    let mut ok = true;
    for kid in objects(s.kids, &mut ok) {
        if kid.id == 0x06 { k.scripts = true; }
        else if kid.id == 0x33 {
            let mut c = Cursor::new(kid.body);
            let count = c.u32v();
            for _ in 0..count.min(4096) {
                if !c.ok { break; }
                let mut g = KGroup::default();
                read_group(&mut c, &mut g);
                if c.ok { k.groups.push(g); }
            }
        } else if kid.id == 0x34 {
            let mut c = Cursor::new(kid.body);
            let count = c.u32v();
            for _ in 0..count.min(200_000) {
                if !c.ok { break; }
                let mut z = KZone::default();
                z.group = c.u32v() as i32;
                read_zone(&mut c, &mut z, files);
                if c.ok { k.zones.push(z); }
            }
        }
    }
    Some(k)
}

fn read_preset(p: &[u8], report: &mut Report) -> Option<KProgram> {
    let mut ok = true;
    let top = objects(p, &mut ok);
    let mut files: Vec<(String, bool)> = Vec::new();
    for o in &top { if o.id == 0x3D || o.id == 0x4B { files = file_list(o); } }
    fn find_program<'a>(list: &[Obj<'a>], depth: i32) -> Option<Obj<'a>> {
        for o in list {
            if o.id == 0x28 { return Some(*o); }
            if depth < 4 && (o.id == 0x29 || o.id == 0x03 || o.id == 0x37) {
                let s = structured_of(o);
                let mut ok2 = true;
                if s.ok {
                    if let Some(r) = find_program(&objects(s.kids, &mut ok2), depth + 1) { return Some(r); }
                }
            }
        }
        None
    }
    let Some(prog) = find_program(&top, 0) else {
        report.error = "The Kontakt preset holds no instrument LYNX SHARE can read (a multi, .nkm, is not imported).".into();
        return None;
    };
    let k = read_program_object(&prog, &files);
    if k.is_none() { report.error = "The Kontakt instrument's data could not be read.".into(); }
    k
}

// ------------------------------------------------------------------------------------------------ NI container
#[derive(Default)]
struct Walk {
    types: HashSet<u32>,
    encrypted: bool, undecodable: bool, product_ids: bool, not_kontakt: bool,
    preset: Vec<u8>, have_preset: bool, budget: i32,
}
impl Walk { fn new() -> Self { Self { budget: 100_000, ..Default::default() } } }

fn walk_chunk(p: &[u8], w: &mut Walk, depth: i32) -> Option<usize> {
    if p.len() < 20 || depth > 64 { return None; }
    w.budget -= 1;
    if w.budget < 0 { return None; }
    let size = u64::from_le_bytes(p[0..8].try_into().unwrap()) as usize;
    if size < 20 || size > p.len() { return None; }
    let typ = u32le(p, 12);
    w.types.insert(typ);
    let mut inner = 0usize;
    if typ != 1 {
        inner = walk_chunk(&p[20..size], w, depth + 1)?;
    }
    let payload = &p[20 + inner..size];
    let mut c = Cursor::new(payload);
    match typ {
        101 => {
            c.u32v(); c.u8v();
            let app = c.u32v();
            if c.ok && app != 2 { w.not_kontakt = true; }
        }
        106 => {
            c.u32v();
            if c.u32v() == 1 {
                c.u32v();
                if c.u32v() > 0 && c.ok { w.product_ids = true; }
            }
        }
        116 => w.encrypted = true,
        109 => {
            if !w.have_preset {
                c.u32v(); c.u32v(); c.u32v();
                let s = c.u32v() as usize;
                c.u32v();
                if c.has(s) && s <= MAX_PRESET {
                    w.preset = c.take(s).unwrap().to_vec();
                    w.have_preset = true;
                }
            }
        }
        115 => {
            c.u32v();
            let compressed = c.u8v();
            if c.ok {
                if compressed != 0 {
                    let full = c.u32v() as usize;
                    let packed = c.u32v() as usize;
                    let decoded = if c.has(packed) && full <= MAX_PRESET {
                        let d = c.take(packed).unwrap().to_vec();
                        fastlz_decode(&d, full)
                    } else { None };
                    match decoded {
                        Some(d) => { let _ = walk_item(&d, w, depth + 1); }
                        None => w.undecodable = true,
                    }
                } else {
                    let rest = &payload[c.at.min(payload.len())..];
                    let _ = walk_item(rest, w, depth + 1);
                }
            }
        }
        _ => {}
    }
    Some(size)
}

fn walk_item(p: &[u8], w: &mut Walk, depth: i32) -> Option<usize> {
    if p.len() < 40 || depth > 32 { return None; }
    w.budget -= 1;
    if w.budget < 0 { return None; }
    let size = u64::from_le_bytes(p[0..8].try_into().unwrap()) as usize;
    if size < 40 || size > p.len() || u32le(p, 8) != 1 || &p[12..16] != b"hsin" { return None; }
    let mut at = 40usize;
    let used = walk_chunk(&p[at..size], w, depth)?;
    at += used;
    if at + 8 > size { return None; }
    let children = u32le(p, at + 4);
    at += 8;
    for _ in 0..children.min(4096) {
        if at + 12 > size { return None; }
        at += 12;
        let child_size = walk_item(&p[at..size], w, depth + 1)?;
        at += child_size;
    }
    Some(size)
}

/// True when the container holds an encryption/authorization item (a licensed library).
pub fn protected_container(d: &[u8]) -> bool {
    let mut w = Walk::new();
    let _ = walk_item(d, &mut w, 0);
    w.encrypted || w.undecodable || (w.product_ids && !w.have_preset)
}

pub fn read_instrument(path: &str, a: &dyn Access, report: &mut Report) -> Option<Program> {
    report.instruments = 1;
    let head = a.read(path, 128 << 20);
    if head.is_empty() {
        report.error = "The file could not be read (or is larger than 128 MB).".into();
        return None;
    }
    let kind = detect(&head);
    let k: KProgram = match kind {
        Kind::Container => {
            let mut w = Walk::new();
            let _ = walk_item(&head, &mut w, 0);
            if w.encrypted || w.undecodable || (w.product_ids && !w.have_preset) {
                report.error = PROTECTED_MSG.into(); return None;
            }
            if w.not_kontakt {
                report.error = "This NI file was not made by Kontakt (another Native Instruments program's preset).".into(); return None;
            }
            if !w.have_preset {
                report.error = "The Kontakt instrument holds no preset data LYNX SHARE can read.".into(); return None;
            }
            let preset = w.preset.clone();
            read_preset(&preset, report)?
        }
        Kind::Kontakt42 => {
            let be = u32le(&head, 0) == 0x1290_A87F;
            let packed = (if be { swap32(u32le(&head, 4)) } else { u32le(&head, 4) }) as usize;
            let full = if head.len() >= 190 { u32le(&head, 186) as usize } else { 0 };
            if head.len() < 222 || packed > head.len() - 222 {
                report.error = "The Kontakt 4.2 instrument is damaged.".into(); return None;
            }
            let Some(decoded) = fastlz_decode(&head[222..222 + packed], full.max(1).min(MAX_PRESET)) else {
                report.error = PROTECTED_MSG.into(); return None;
            };
            read_preset(&decoded, report)?
        }
        Kind::Kontakt1 | Kind::Kontakt2 => {
            let k2 = kind == Kind::Kontakt2;
            if k2 && head.len() >= 46 {
                let be = u32le(&head, 0) == 0x1290_A87F || u32le(&head, 0) == 0x01EF_85AB;
                let mono = if be { swap32(u32le(&head, 42)) } else { u32le(&head, 42) };
                if mono == 1 {
                    report.error = "Kontakt monoliths (instrument and samples in one file) are not imported. Load Kontakt as a plugin to play it.".into();
                    return None;
                }
            }
            let start = if k2 { 170 } else { 36 };
            let xml_bytes = if head.len() > start {
                lynx_formats::inflate::inflate_zlib(&head[start..], false, MAX_PRESET)
            } else { None };
            let Some(xml_bytes) = xml_bytes.filter(|v| !v.is_empty()) else {
                report.error = if k2 { PROTECTED_MSG.into() } else { "The Kontakt 1 instrument is damaged.".into() };
                return None;
            };
            let text = String::from_utf8_lossy(&xml_bytes).into_owned();
            read_xml(&text, k2, report)?
        }
        Kind::Monolith => {
            report.error = "Kontakt monoliths (instrument and samples in one file) are not imported. Load Kontakt as a plugin to play it.".into();
            return None;
        }
        Kind::Unknown => {
            report.error = "This is not a Kontakt instrument LYNX SHARE recognizes.".into();
            return None;
        }
    };
    to_program(&k, path, a, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct Mem { files: RefCell<HashMap<String, Vec<u8>>> }
    impl Access for Mem {
        fn exists(&self, p: &str) -> bool { self.files.borrow().contains_key(p) }
        fn read(&self, p: &str, limit: usize) -> Vec<u8> { self.files.borrow().get(p).map(|v| v[..v.len().min(limit)].to_vec()).unwrap_or_default() }
        fn read_at(&self, p: &str, at: u64, n: usize) -> Vec<u8> {
            let f = self.files.borrow();
            match f.get(p) { Some(v) if (at as usize) + n <= v.len() => v.get(at as usize..at as usize + n).map(|s| s.to_vec()).unwrap_or_default(), _ => Vec::new() }
        }
        fn size(&self, p: &str) -> u64 { self.files.borrow().get(p).map_or(0, |v| v.len() as u64) }
        fn separator(&self) -> char { '/' }
    }

    fn k2_file(xml: &str) -> Vec<u8> {
        // 170-byte header: magic 12 90 A8 7F (LE 0x7FA89012), at4 != 0x24, version word 0, then zlib XML
        let mut f = vec![0u8; 170];
        f[0..4].copy_from_slice(&0x7FA8_9012u32.to_le_bytes());
        f[4..8].copy_from_slice(&0x1000u32.to_le_bytes());
        let comp = lynx_formats::inflate::zlib_stored(xml.as_bytes());
        f.extend_from_slice(&comp);
        f
    }

    #[test]
    fn detect_kinds_and_protection() {
        assert_eq!(detect(b""), Kind::Unknown);
        assert_eq!(detect(&[0u8; 20]), Kind::Unknown);
        let mut k2 = vec![0u8; 170];
        k2[0..4].copy_from_slice(&0x7FA8_9012u32.to_le_bytes());
        k2[4..8].copy_from_slice(&0x1000u32.to_le_bytes());
        assert_eq!(detect(&k2), Kind::Kontakt2);
        let mut cont = vec![0u8; 40];
        cont[12..16].copy_from_slice(b"hsin");
        assert_eq!(detect(&cont), Kind::Container);
        assert!(!protected_container(&cont)); // truncated walk: nothing marked
        let mut mono = b"/\\ NI FC MTD  /\\".to_vec(); mono.resize(20, 0);
        assert_eq!(detect(&mono), Kind::Monolith);
    }

    #[test]
    fn fastlz_literals_and_copy() {
        // literal run: ctrl 2 (3 bytes), then a copy: ctrl (7<<5)|... construct via known-good bytes:
        // out="abcdabcd": [ctrl=3? no: first byte top bits level: (3<<5)|3? first ctrl &31]
        // Simpler: literal-only stream "hello" : byte0 = (0<<5)|4 -> run 5
        let s: &[u8] = &[(4u8), b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(fastlz_decode(s, 100).unwrap(), b"hello".to_vec());
        // copy: literal "ab", then ctrl = (1<<5)|0=32 -> len 3, lo=1 -> back 2 -> copies "aba"
        let s2: &[u8] = &[1, b'a', b'b', 32, 1];
        assert_eq!(fastlz_decode(s2, 100).unwrap(), b"ababa".to_vec());
        assert!(fastlz_decode(&[0xFF, 1, 2], 2).is_none()); // over max / level byte 0xFF -> level 8 invalid
        assert!(fastlz_decode(&[31, 1], 100).is_none()); // run 32 truncated
    }

    #[test]
    fn k2_paths_decode() {
        let mut lib = Some(false);
        assert_eq!(decode_k2_path("plain\\path.wav", &mut lib), "plain/path.wav");
        // @d005Audio + @F<11 fixed>name: build: "@" "d" "005" "Audio" "F" + 11 chars + "kick.wav"
        let enc = format!("@d005AudioF{}kick.wav", "0123456789A");
        assert_eq!(decode_k2_path(&enc, &mut lib), "Audio/kick.wav");
        assert_eq!(decode_k2_path("@m", &mut lib), "");
        assert_eq!(lib, Some(true));
        assert_eq!(decode_k2_path("", &mut lib), "");
        assert_eq!(decode_k2_path("@x9", &mut lib), "");
    }

    #[test]
    fn reads_kontakt2_xml_instrument() {
        let m = Mem { files: RefCell::new(HashMap::new()) };
        m.files.borrow_mut().insert("/inst/inst.nki".into(), k2_file(XML));
        m.files.borrow_mut().insert("/inst/kick.wav".into(), vec![0u8; 10]);
        m.files.borrow_mut().insert("/inst/sub/snare.wav".into(), vec![0u8; 10]);
        assert_eq!(detect(&m.read("/inst/inst.nki", 1 << 20)), Kind::Kontakt2);
        let mut rep = Report::default();
        let prog = read_instrument("/inst/inst.nki", &m, &mut rep).expect("program");
        assert_eq!(prog.name, "TestInst");
        assert_eq!(prog.zones.len(), 2);
        assert!(prog.zones[0].path.ends_with("kick.wav"));
        assert!(prog.zones[1].path.ends_with("snare.wav"));
        assert_eq!((prog.zones[0].low_key, prog.zones[0].high_key, prog.zones[0].root), (0, 59, 36));
        assert_eq!((prog.zones[1].low_key, prog.zones[1].root), (60, 48));
        assert_eq!(prog.zones[0].loop_mode, 2);
        // zones of the muted group are skipped and reported
        assert!(rep.skipped.iter().any(|s| s.contains("muted") || s.contains("script")), "{:?}", rep.skipped);
        // malformed inputs never panic
        for n in [0usize, 3, 100, 169, 171, 200] {
            let bytes = k2_file(XML);
            m.files.borrow_mut().insert("/bad.nki".into(), bytes[..n.min(bytes.len())].to_vec());
            let mut r = Report::default();
            let _ = read_instrument("/bad.nki", &m, &mut r);
        }
        let mut r = Report::default();
        m.files.borrow_mut().insert("/junk.nki".into(), b"junkjunkjunk".to_vec());
        assert!(read_instrument("/junk.nki", &m, &mut r).is_none());
    }

    #[test]
    fn detect_all_magic_variants() {
        let at = |m: u32, len: usize| {
            let mut d = vec![0u8; len];
            if len >= 4 { d[0..4].copy_from_slice(&m.to_le_bytes()); }
            d
        };
        // Kontakt 1 (and the multi magic, which maps to it too)
        for m in [0xB36E_E55Eu32, 0x5EE5_6EB3, 0xA4D6_E55A, 0x5AE5_D6A4] {
            assert_eq!(detect(&at(m, 20)), Kind::Kontakt1, "{m:#x}");
        }
        // Kontakt 1.5: the same magics with 0x24 at byte 4
        for m in [0x7FA8_9012u32, 0xAB85_EF01] {
            let mut d = at(m, 20);
            d[4..8].copy_from_slice(&0x24u32.to_le_bytes());
            assert_eq!(detect(&d), Kind::Kontakt1, "{m:#x}");
        }
        for m in [0x1290_A87Fu32, 0x01EF_85AB] {
            let mut d = at(m, 20);
            d[4..8].copy_from_slice(&0x24u32.to_be_bytes());
            assert_eq!(detect(&d), Kind::Kontakt1, "{m:#x}");
        }
        // version 0x110: Kontakt 4.2, else Kontakt 2
        let mut d = at(0x7FA8_9012, 20);
        d[8] = 0x10; d[9] = 0x01;
        assert_eq!(detect(&d), Kind::Kontakt42);
        let mut d = at(0x1290_A87F, 20);
        d[8] = 0x01; d[9] = 0x10;
        assert_eq!(detect(&d), Kind::Kontakt42);
        assert_eq!(detect(&at(0x7FA8_9012, 20)), Kind::Kontakt2);
        // monolith, and the container check comes first
        let mut mono = b"/\\ NI FC MTD  /\\".to_vec();
        mono.extend_from_slice(&[0; 4]);
        assert_eq!(detect(&mono), Kind::Monolith);
        let mut both = mono.clone();
        both[12..16].copy_from_slice(b"hsin");
        assert_eq!(detect(&both), Kind::Container);
        // under 16 bytes: only a container can still be seen
        assert_eq!(detect(b"/\\ NI FC MTD  /"), Kind::Unknown);
        assert_eq!(detect(&at(0x7FA8_9012, 15)), Kind::Unknown);
    }

    #[test]
    fn fastlz_levels_lengths_and_limits() {
        assert_eq!(fastlz_decode(&[], 10), Some(Vec::new()));
        // only levels 1 and 2 (top 3 bits of the first byte)
        assert!(fastlz_decode(&[0x40], 10).is_none());
        assert!(fastlz_decode(&[0xFF], 10).is_none());
        // a literal run that is truncated or over the output limit
        assert!(fastlz_decode(&[4, b'h'], 10).is_none());
        assert!(fastlz_decode(&[4, b'h', b'e', b'l', b'l', b'o'], 4).is_none());
        assert_eq!(fastlz_decode(&[4, b'h', b'e', b'l', b'l', b'o'], 5).unwrap(), b"hello");
        // a copy that reaches before the output start
        assert!(fastlz_decode(&[0, b'a', 32, 5], 100).is_none());
        // a copy over the output limit (1 literal + a 3-byte copy)
        assert!(fastlz_decode(&[0, b'a', 32, 0], 3).is_none());
        assert_eq!(fastlz_decode(&[0, b'a', 32, 0], 4).unwrap(), b"aaaa");
        // level 1: one extended length byte
        let l1 = [0x02, b'a', b'b', b'c', 0xE0, 1, 0];
        let out = fastlz_decode(&l1, 13).unwrap();
        assert_eq!(out.len(), 13);
        assert_eq!(&out[..3], b"abc");
        assert!(out[3..].iter().all(|&b| b == b'c'));
        // level 2: the extended length runs over 255 bytes
        let l2 = [0x22, b'a', b'b', b'c', 0xE0, 255, 1, 0];
        assert!(fastlz_decode(&l2, 267).is_none());
        let out = fastlz_decode(&l2, 268).unwrap();
        assert_eq!(out.len(), 268);
        assert!(out[3..].iter().all(|&b| b == b'c'));
    }

    #[test]
    fn k2_path_verbs_and_escapes() {
        let mut lib = Some(false);
        assert_eq!(decode_k2_path("plain\\path.wav", &mut lib), "plain/path.wav");
        assert_eq!(lib, Some(false));
        // v: a leading slash only when the name has no ':'; d: no slash
        assert_eq!(decode_k2_path("@v003foof123456x.wav", &mut lib), "/foo/x.wav");
        assert_eq!(decode_k2_path("@v003a:bf123456x.wav", &mut lib), "a:b/x.wav");
        assert_eq!(decode_k2_path("@d003Dirf123456x.wav", &mut lib), "Dir/x.wav");
        assert_eq!(decode_k2_path("@v001Ad001Bf123456x.wav", &mut lib), "/A/B/x.wav");
        assert_eq!(decode_k2_path("@bf123456x.wav", &mut lib), "../x.wav");
        // the loop needs a final F / f / m: a complete v / d / b verb at the end returns nothing
        assert_eq!(decode_k2_path("@v003foo", &mut lib), "");
        assert_eq!(decode_k2_path("@d003Dir", &mut lib), "");
        assert_eq!(decode_k2_path("@b", &mut lib), "");
        // counted names: a short count field or a length past the end
        assert_eq!(decode_k2_path("@v12", &mut lib), "");
        assert_eq!(decode_k2_path("@v005ab", &mut lib), "");
        // F / f skip 11 / 6 fixed bytes, then the rest is the name
        assert_eq!(decode_k2_path("@f123456tail", &mut lib), "tail");
        assert_eq!(decode_k2_path("@F0123456789Atail", &mut lib), "tail");
        // %XXXX is a UTF-8 code point; a bad one stays literal
        assert_eq!(decode_k2_path("a%0020b", &mut lib), "a b");
        assert_eq!(decode_k2_path("%00E9", &mut lib), "é");
        assert_eq!(decode_k2_path("%20AC", &mut lib), "€");
        assert_eq!(decode_k2_path("%ZZZZ", &mut lib), "%ZZZZ");
        assert_eq!(decode_k2_path("a%12", &mut lib), "a%12");
        // m marks a library path and stops
        assert_eq!(decode_k2_path("@m", &mut lib), "");
        assert_eq!(lib, Some(true));
    }

    fn chunk(typ: u32, payload: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&((20 + payload.len()) as u64).to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&typ.to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(payload);
        c
    }
    fn container(inner: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((40 + inner.len() + 8) as u64).to_le_bytes());
        v.extend_from_slice(&1u32.to_le_bytes());
        v.extend_from_slice(b"hsin");
        v.resize(40, 0);
        v.extend_from_slice(inner);
        v.extend_from_slice(&[0u8; 8]); // child count at +4
        v
    }
    // Every non-leaf chunk starts with a nested chunk; its own fields follow it.
    fn typed(typ: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = chunk(1, &[]);
        b.extend_from_slice(payload);
        chunk(typ, &b)
    }

    #[test]
    fn protected_container_flags_encryption_product_and_bad_data() {
        // an encryption item
        let c = container(&typed(116, &[]));
        assert!(protected_container(&c));
        // product ids without a preset
        let ids = [0u32, 1, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        assert!(protected_container(&container(&typed(106, &ids))));
        let none = [0u32, 1, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        assert!(!protected_container(&container(&typed(106, &none))));
        // an app id other than Kontakt is not "protected" (the reader reports it separately)
        let app = [0u32, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        assert!(!protected_container(&container(&typed(101, &app))));
        // a compressed sub-tree that cannot be decoded
        let mut bad = vec![0u8, 0, 0, 0, 1, 100, 0, 0, 0, 5, 0, 0, 0, 1, 2];
        assert!(protected_container(&container(&typed(115, &bad))));
        bad[4] = 0; // uncompressed: the rest is walked as an item (too short here)
        assert!(!protected_container(&container(&typed(115, &bad))));
        // a truncated container is not marked
        assert!(!protected_container(&container(&typed(116, &[]))[..30]));
    }

    const XML: &str = "<K2_Program name=\"TestInst\" version=\"0.5\">\
        <Parameters><V name=\"volume\" value=\"0.5\"/><V name=\"pan\" value=\"0.0\"/><V name=\"tune\" value=\"1.0\"/></Parameters>\
        <Scripts><Script>x</Script></Scripts>\
        <Groups><K2_Group index=\"0\" name=\"G1\">\
        <Parameters><V name=\"volume\" value=\"1.0\"/><V name=\"pan\" value=\"0.25\"/></Parameters>\
        <IntModulators><K2_IntMod><Parameters><V name=\"bypass\" value=\"no\"/></Parameters>\
        <Targets><Target><Parameters><V name=\"target\" value=\"volume\"/><V name=\"intensity\" value=\"1.0\"/></Parameters></Target></Targets>\
        <Envelope type=\"ahdsr\"><Parameters><V name=\"attack\" value=\"10\"/><V name=\"decay\" value=\"100\"/><V name=\"sustain\" value=\"0.75\"/><V name=\"release\" value=\"50\"/></Parameters></Envelope>\
        </K2_IntMod></IntModulators></K2_Group>\
        <K2_Group index=\"1\" name=\"Muted\"><Parameters><V name=\"muted\" value=\"yes\"/></Parameters></K2_Group></Groups>\
        <Zones>\
        <K2_Zone groupIdx=\"0\"><Parameters><V name=\"lowKey\" value=\"0\"/><V name=\"highKey\" value=\"59\"/><V name=\"rootKey\" value=\"36\"/><V name=\"zonePan\" value=\"-0.25\"/></Parameters>\
        <Sample><Parameters><V name=\"file\" value=\"kick.wav\"/></Parameters></Sample>\
        <Loops><Loop><Parameters><V name=\"mode\" value=\"until_end\"/><V name=\"loopStart\" value=\"10\"/><V name=\"loopLength\" value=\"90\"/></Parameters></Loop></Loops></K2_Zone>\
        <K2_Zone groupIdx=\"0\"><Parameters><V name=\"lowKey\" value=\"60\"/><V name=\"rootKey\" value=\"48\"/></Parameters>\
        <Sample><Parameters><V name=\"file_ex2\" value=\"sub/snare.wav\"/></Parameters></Sample></K2_Zone>\
        <K2_Zone groupIdx=\"1\"><Parameters/></K2_Zone>\
        </Zones></K2_Program>";
}

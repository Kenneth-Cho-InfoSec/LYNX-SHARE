//! Multisample instruments from other samplers opened as DirectWave channels: the neutral `Zone`/`Program`
//! model, writing a version-38 DirectWave state from it, `.dwp`/`.dwb` state extraction, sample-location
//! search, format probing, `store_samples`, and the format dispatch (`import_file`/`read_program`).
//! Port of `core/SamplerImport.{h,cpp}` (model half; the DirectWave voice engine stays in the dsp crates).
//! Plus the FL project wiring: DirectWave channels of an FLP (via `lynx-formats`' FlpImport model) become
//! `ChannelDef`s through `directwave::import_channel`.
//!
//! Malformed input never panics: all byte reads are bounds-checked.

use std::collections::BTreeMap;

use lynx_core::song::channel::ChannelDef;

use crate::directwave;

// ------------------------------------------------------------------------------------------------ neutral program
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub name: String,
    pub path: String,
    pub wav: Vec<u8>,
    pub root: i32, pub low_key: i32, pub high_key: i32, pub low_vel: i32, pub high_vel: i32,
    pub coarse: i32, pub fine: i32, pub key_track: i32,
    pub gain_db: f64, pub pan: f64,
    pub loop_mode: i32, pub loop_start: i64, pub loop_end: i64, pub offset: i64,
    pub exclusive_group: i32, pub alt_group: i32,
    pub attack: f64, pub decay: f64, pub release: f64, pub sustain: f64,
    pub frames: i64, pub channels: i32, pub bits: i32, pub rate: f64,
    pub filter_type: i32, pub filter_hz: f64, pub filter_res: f64,
    pub mod_attack: f64, pub mod_decay: f64, pub mod_sustain: f64, pub mod_release: f64,
    pub mod_to_cutoff: i32, pub mod_to_pitch: i32,
    pub lfo_hz: f64, pub lfo_fade: f64, pub lfo_to_pitch: i32,
    pub trigger: i32, pub switch_low: i32, pub switch_high: i32, pub switch_default: i32,
    pub release_decay: f64,
}
impl Default for Zone {
    fn default() -> Self {
        Self {
            name: String::new(), path: String::new(), wav: Vec::new(),
            root: 60, low_key: 0, high_key: 127, low_vel: 0, high_vel: 127,
            coarse: 0, fine: 0, key_track: 100, gain_db: 0.0, pan: 0.0,
            loop_mode: 0, loop_start: 0, loop_end: 0, offset: 0,
            exclusive_group: 0, alt_group: 0,
            attack: -1.0, decay: -1.0, release: -1.0, sustain: -1.0,
            frames: 0, channels: 1, bits: 16, rate: 44100.0,
            filter_type: 0, filter_hz: 0.0, filter_res: -1.0,
            mod_attack: -1.0, mod_decay: -1.0, mod_sustain: -1.0, mod_release: -1.0,
            mod_to_cutoff: 0, mod_to_pitch: 0, lfo_hz: 0.0, lfo_fade: 0.0, lfo_to_pitch: 0,
            trigger: 0, switch_low: -1, switch_high: -1, switch_default: -1, release_decay: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group { pub index: i32, pub mode: i32 }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program { pub name: String, pub zones: Vec<Zone>, pub groups: Vec<Group> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub format: String, pub name: String, pub instruments: i32, pub instrument: i32,
    pub zones: i32, pub missing_samples: i32, pub skipped: Vec<String>, pub error: String,
}

// ------------------------------------------------------------------------------------------------ file access
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlPathRoots {
    pub factory_data: String, pub data: String, pub user_data: String,
    pub shared_data: String, pub downloads_data: String, pub home: String,
}

/// Replaces `%NAME%` FL path variables from `roots` (case-insensitive); unknown variables stay as-is.
pub fn resolve_fl_path(path: &str, roots: &FlPathRoots) -> String {
    let vars: [(&str, &str); 6] = [
        ("%FLSTUDIOFACTORYDATA%", &roots.factory_data),
        ("%FLSTUDIODATA%", &roots.data),
        ("%FLSTUDIOUSERDATA%", &roots.user_data),
        ("%ILSHAREDDATA%", &roots.shared_data),
        ("%FLSTUDIODOWNLOADSDATA%", &roots.downloads_data),
        ("%USERPROFILE%", &roots.home),
    ];
    let upper = path.to_ascii_uppercase();
    let mut out = String::new();
    let mut i = 0usize;
    let bytes = path.as_bytes();
    while i < path.len() {
        let mut matched = false;
        if bytes[i] == b'%' {
            for (var, val) in &vars {
                if upper[i..].starts_with(var) {
                    out.push_str(val);
                    i += var.len();
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            // copy one UTF-8 char
            let ch_len = utf8_len(bytes[i]);
            let end = (i + ch_len).min(path.len());
            out.push_str(&path[i..end]);
            i = end.max(i + 1);
        }
    }
    out
}
fn utf8_len(b: u8) -> usize {
    if b < 0x80 { 1 } else if b >> 5 == 0b110 { 2 } else if b >> 4 == 0b1110 { 3 } else if b >> 3 == 0b11110 { 4 } else { 1 }
}

/// `path` with its letter case as on disk (POSIX), or unchanged when it cannot be matched.
pub fn existing_path_ignoring_case(path: &str) -> String {
    if path.is_empty() { return path.to_string(); }
    let sep = if cfg!(unix) { '/' } else { '\\' };
    let absolute = path.starts_with('/') || path.starts_with('\\');
    let root = if absolute { sep.to_string() } else { String::new() };
    let mut cur = if root.is_empty() { ".".to_string() } else { root.clone() };
    let mut matched_any = false;
    for part in path.split(['/', '\\']) {
        if part.is_empty() || part == "." { continue; }
        if part == ".." { cur = join_path(&cur, part, sep); continue; }
        let Ok(entries) = std::fs::read_dir(if cur == "." { "." } else { &cur }) else { return path.to_string() };
        let mut found: Option<String> = None;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case(part) { found = Some(name); break; }
        }
        let Some(name) = found else { return path.to_string() };
        matched_any = true;
        cur = if cur == "." { name } else { join_path(&cur, &name, sep) };
    }
    if matched_any { cur } else { path.to_string() }
}

fn join_path(folder: &str, name: &str, sep: char) -> String {
    if folder.is_empty() { return name.to_string(); }
    let last = folder.chars().last().unwrap();
    if last == '/' || last == '\\' { format!("{folder}{name}") } else { format!("{folder}{sep}{name}") }
}

/// What the parsers need from the file system. Implementors must be total: missing/unreadable is
/// empty/false/0, never an error value the caller must handle.
pub trait Access {
    fn exists(&self, path: &str) -> bool;
    /// First `min(size, limit)` bytes (empty: missing or unreadable).
    fn read(&self, path: &str, limit: usize) -> Vec<u8>;
    /// `count` bytes at `offset`; empty = unreadable (short reads allowed: callers check length).
    fn read_at(&self, path: &str, offset: u64, count: usize) -> Vec<u8>;
    /// 0 = missing.
    fn size(&self, path: &str) -> u64;
    /// Stores embedded audio as a WAV; returns its path ("" = failed).
    fn save_wav(&self, wav: &[u8], name: &str) -> String { let _ = (wav, name); String::new() }
    /// A file named `file_name` below `folder`; "" = none.
    fn find_below(&self, folder: &str, file_name: &str) -> String { let _ = (folder, file_name); String::new() }
    fn separator(&self) -> char { '\\' }
    fn roots(&self) -> FlPathRoots { FlPathRoots::default() }
}

fn file_exists(a: &dyn Access, path: &str) -> bool { !path.is_empty() && a.exists(path) }

// ------------------------------------------------------------------------------------------------ chunk writer
struct Out { b: Vec<u8> }
impl Out {
    fn new() -> Self { Self { b: Vec::new() } }
    fn u8(&mut self, v: u8) { self.b.push(v); }
    fn u16(&mut self, v: u16) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn u32(&mut self, v: u32) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn i32(&mut self, v: i32) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn i64(&mut self, v: i64) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn f32(&mut self, v: f32) { self.b.extend_from_slice(&v.to_le_bytes()); }
    fn put(&mut self, p: &[u8]) { self.b.extend_from_slice(p); }
    fn open(&mut self, id: u32) -> usize { self.u32(id); let at = self.b.len(); self.i64(0); at }
    fn close(&mut self, at: usize) {
        let size = (self.b.len() - at - 8) as i64;
        self.b[at..at + 8].copy_from_slice(&size.to_le_bytes());
    }
    fn chunk(&mut self, id: u32, body: &[u8]) { let at = self.open(id); self.put(body); self.close(at); }
}
fn hex(h: &str) -> Vec<u8> {
    let nib = |c: u8| -> u8 { if c <= b'9' { c - b'0' } else { c - b'a' + 10 } };
    let b = h.as_bytes();
    (0..b.len() / 2).map(|i| (nib(b[2 * i]) << 4) | nib(b[2 * i + 1])).collect()
}
const K_STRETCH: &str = "00000000003f0000003f0000803f";
const K_SENDS: &str = "0000003f0000003f0000003f0000803f0000000000000000000000000000000000000000000000000000000000000000";
const K_FILTER: &str = "00000000c8e3f13e0000003f0000000000000000";
const K_FX: &str = "00000000000000803f";
const K_FX_LAST: &str = "000000003f0000803f";
const K_MODENV: &str = "000000000000003f0000003f0000803e";
const K_LFO1: &str = "00000000cdcccc3d0000803f0000000000000000";
const K_LFO2: &str = "00000000cdcc0c3f0000803f0000000000000000";
const K_ROUTES: [&str; 3] = ["020002000000803f", "030022000000403f", "0c0001000000003f"];
const K_ROUTE_EMPTY: &str = "000000000000003f";
const K_DELAY: &str = "00000000403f0000403f0000003f0000403f";
const K_REVERB: &str = "000000803e0000003f0000403f0000803e";
const K_CHORUS: &str = "000000803e0000003f0000803e00000000";
const K_PROG_LFO: &str = "00000000cdcccc3d0000803f0000000000000000";

fn time_value(seconds: f64) -> f32 {
    if !(seconds > 0.001) { return 0.0; }
    ((seconds - 0.001) / 10.0).powf(0.25).clamp(0.0, 1.0) as f32
}
fn cutoff_value(hz: f64) -> f32 {
    if !(hz > 0.0) { return 1.0; }
    ((12.0 * (hz / 440.0).log2() + 60.0) / 127.0).clamp(0.0, 1.0) as f32
}

fn write_zone(o: &mut Out, z: &Zone) {
    let zone = o.open(3);
    {
        let at = o.open(0x1F4);
        o.u8(z.root.clamp(0, 127) as u8);
        let lo = z.low_key.clamp(0, 127); let lv = z.low_vel.clamp(0, 127);
        o.u8(lo as u8); o.u8(z.high_key.clamp(lo, 127) as u8);
        o.u8(lv as u8); o.u8(z.high_vel.clamp(lv, 127) as u8);
        o.u8(z.exclusive_group.clamp(0, 255) as u8); o.u8(0); o.u8(0); o.u8(0);
        o.f32((10f64.powf(z.gain_db.min(0.0) / 20.0)).clamp(0.0, 1.0) as f32);
        o.f32((0.5 + 0.5 * z.pan).clamp(0.0, 1.0) as f32);
        o.i32(z.alt_group.clamp(0, 99));
        o.u32(512);
        o.close(at);
    }
    o.chunk(0x1F5, z.name.as_bytes());
    o.chunk(0x1F6, z.path.as_bytes());
    {
        let at = o.open(0x1F7);
        let frames = z.frames.max(0);
        o.i64(frames);
        o.i32(z.channels.clamp(1, 2));
        o.i32(16);
        o.f32(if z.rate > 0.0 { z.rate } else { 44100.0 } as f32);
        o.i32(z.loop_mode.clamp(0, 4));
        let clamp_point = |v: i64| -> i32 { v.clamp(0, if frames > 0 { frames } else { 0x7FFF_FFFF }) as i32 };
        o.i32(clamp_point(z.loop_start)); o.i32(clamp_point(z.loop_end)); o.i32(clamp_point(z.offset));
        o.i32(if z.bits == 16 { 16 } else { 32 });
        o.close(at);
    }
    {
        let coarse = z.coarse + z.fine / 100; let fine = z.fine % 100;
        let at = o.open(0x1F8);
        o.f32(0.5);
        o.u8(coarse.clamp(-127, 127) as i8 as u8);
        o.u8(fine.clamp(-127, 127) as i8 as u8);
        o.u16(z.key_track.clamp(-1200, 1200) as i16 as u16);
        o.close(at);
    }
    o.chunk(0x1F9, &hex(K_STRETCH));
    o.chunk(0x1FA, &hex(K_SENDS));
    if (1..=7).contains(&z.filter_type) {
        let at = o.open(0x1FB);
        o.u8(z.filter_type as u8); o.u8(0); o.u8(0); o.u8(0);
        o.f32(cutoff_value(z.filter_hz));
        o.f32(if z.filter_res >= 0.0 { z.filter_res.clamp(0.0, 1.0) } else { 0.5 } as f32);
        o.f32(0.0); o.f32(0.0);
        o.close(at);
    } else {
        o.chunk(0x1FB, &hex(K_FILTER));
    }
    o.chunk(0x1FB, &hex(K_FILTER));
    o.chunk(0x1FC, &[0, 0]);
    {
        let at = o.open(0x1FD);
        o.f32(if z.attack >= 0.0 { time_value(z.attack) } else { 0.0 });
        o.f32(if z.decay >= 0.0 { time_value(z.decay) } else { 0.5 });
        o.f32(if z.sustain >= 0.0 { (z.sustain.clamp(0.0, 1.0)).sqrt() as f32 } else { 1.0 });
        o.f32(if z.release >= 0.0 { time_value(z.release) } else { 0.25 });
        o.close(at);
    }
    o.chunk(0x1FE, &hex(K_FX)); o.chunk(0x1FF, &hex(K_FX)); o.chunk(0x200, &hex(K_FX)); o.chunk(0x201, &hex(K_FX_LAST));
    let mod_env_set = z.mod_to_cutoff != 0 || z.mod_to_pitch != 0;
    if mod_env_set {
        let at = o.open(0x202);
        o.f32(if z.mod_attack >= 0.0 { time_value(z.mod_attack) } else { 0.0 });
        o.f32(if z.mod_decay >= 0.0 { time_value(z.mod_decay) } else { 0.5 });
        o.f32(if z.mod_sustain >= 0.0 { (z.mod_sustain.clamp(0.0, 1.0)).sqrt() as f32 } else { 0.5 });
        o.f32(if z.mod_release >= 0.0 { time_value(z.mod_release) } else { 0.25 });
        o.close(at);
    } else {
        o.chunk(0x202, &hex(K_MODENV));
    }
    o.chunk(0x202, &hex(K_MODENV));
    if z.lfo_to_pitch != 0 && z.lfo_hz > 0.0 {
        let at = o.open(0x203);
        o.u8(0); o.u8(0); o.u8(0); o.u8(0);
        o.f32((z.lfo_hz / 20.0).sqrt().clamp(0.0, 1.0) as f32);
        o.f32(1.0); o.f32(time_value(z.lfo_fade)); o.f32(0.0);
        o.close(at);
    } else {
        o.chunk(0x203, &hex(K_LFO1));
    }
    o.chunk(0x203, &hex(K_LFO2));
    let mut routes: Vec<Vec<u8>> = Vec::new();
    let mut route = |routes: &mut Vec<Vec<u8>>, src: u16, dst: u16, share: f64| {
        let e = share.clamp(-1.0, 1.0);
        let mut r = Out::new();
        r.u16(src); r.u16(dst);
        r.f32((0.5 + 0.5 * e.cbrt()).clamp(0.0, 1.0) as f32);
        routes.push(r.b);
    };
    if z.mod_to_cutoff != 0 && z.filter_type > 0 { route(&mut routes, 9, 7, z.mod_to_cutoff as f64 / 12700.0); }
    if z.mod_to_pitch != 0 { route(&mut routes, 9, 1, z.mod_to_pitch as f64 / 2400.0); }
    if z.lfo_to_pitch != 0 && z.lfo_hz > 0.0 { route(&mut routes, 11, 1, z.lfo_to_pitch as f64 / 2400.0); }
    for i in 0..16 {
        if i < 3 { o.chunk(0x204, &hex(K_ROUTES[i])); }
        else if i - 3 < routes.len() { let r = routes[i - 3].clone(); o.chunk(0x204, &r); }
        else { o.chunk(0x204, &hex(K_ROUTE_EMPTY)); }
    }
    if z.trigger != 0 || z.switch_low >= 0 {
        let lz = directwave::Zone {
            lynx: true, trigger: if z.trigger == 1 { 1 } else { 0 },
            switch_low: z.switch_low, switch_high: z.switch_high, switch_default: z.switch_default,
            release_decay: z.release_decay.max(0.0) as f32, ..Default::default()
        };
        o.chunk(directwave::LYNX_ZONE_RECORD, &directwave::lynx_zone_record(&lz));
    }
    o.chunk(4, &[]);
    o.close(zone);
}

/// A DirectWave state (version 38) holding `program` as its only program.
pub fn build_state(program: &Program) -> Vec<u8> {
    let mut o = Out::new();
    o.u32(38);
    o.chunk(6, &[0u8; 16]);
    let prog = o.open(1);
    {
        let at = o.open(0x64);
        o.i32(0); o.u8(0); o.u8(0);
        o.f32(1.0); o.f32(0.0);
        o.u32(program.zones.len() as u32);
        for _ in 0..12 { o.u8(0); }
        o.close(at);
    }
    o.chunk(0x66, program.name.as_bytes());
    o.chunk(0x68, &[0u8; 10]);
    o.chunk(0x69, &hex(K_DELAY));
    o.chunk(0x6A, &hex(K_REVERB));
    o.chunk(0x6B, &hex(K_CHORUS));
    o.chunk(0x6C, &hex(K_PROG_LFO));
    o.chunk(0x6C, &hex(K_PROG_LFO));
    for _ in 0..4 { o.chunk(0x6D, &[0u8; 4]); }
    for i in 0..100 {
        let mut mode = 0;
        for g in &program.groups { if g.index == i { mode = g.mode.clamp(0, 3); } }
        let at = o.open(0x6E);
        o.i32(i); o.u8(mode as u8); o.f32(1.0); o.f32(0.0);
        o.close(at);
    }
    for z in &program.zones { write_zone(&mut o, z); }
    o.chunk(2, &[]);
    o.close(prog);
    o.b
}

// ------------------------------------------------------------------------------------------------ reading .dwp/.dwb
fn normalise(p: &[u8], o: &mut Out, depth: i32) -> bool {
    let mut at = 0usize;
    while at + 12 <= p.len() {
        let id = u32::from_le_bytes(p[at..at + 4].try_into().unwrap());
        let size = u64::from_le_bytes(p[at + 4..at + 12].try_into().unwrap());
        if size > (p.len() - at - 12) as u64 { return false; }
        let body = &p[at + 12..at + 12 + size as usize];
        if (id == 1 && depth == 0) || (id == 3 && depth == 1) {
            let c = o.open(id);
            if !normalise(body, o, depth + 1) { return false; }
            o.close(c);
        } else {
            o.chunk(id, body);
        }
        at += 12 + size as usize;
    }
    true
}

/// The state inside a DirectWave program/bank file (versions 36..38), chunks validated; None otherwise.
pub fn state_of_file(file: &[u8]) -> Option<Vec<u8>> {
    if file.len() < 8 || (&file[0..4] != b"DwPr" && &file[0..4] != b"DwBk") { return None; }
    let version = u32::from_le_bytes(file[4..8].try_into().unwrap());
    if !(36..=38).contains(&version) { return None; }
    let mut o = Out::new();
    o.u32(version);
    if !normalise(&file[8..], &mut o, 0) { return None; }
    Some(o.b)
}

fn lower(s: &str) -> String { s.to_ascii_lowercase() }
fn without_extension(path: &str) -> String {
    let file_start = path.rfind(['\\', '/']).map(|i| i + 1).unwrap_or(0);
    match path[file_start..].rfind('.') {
        Some(d) => path[..file_start + d].to_string(),
        None => path.to_string(),
    }
}
fn folder_of(path: &str) -> String {
    match path.rfind(['\\', '/']) { Some(i) => path[..i].to_string(), None => String::new() }
}
fn join(folder: &str, name: &str, separator: char) -> String {
    if folder.is_empty() { return name.to_string(); }
    let last = folder.chars().last().unwrap();
    if last == '\\' || last == '/' { format!("{folder}{name}") } else { format!("{folder}{separator}{name}") }
}
pub fn file_name_of(path: &str) -> String {
    match path.rfind(['\\', '/']) { Some(i) => path[i + 1..].to_string(), None => path.to_string() }
}
pub fn extension_of(path: &str) -> String {
    let name = file_name_of(path);
    match name.rfind('.') { Some(d) => lower(&name[d + 1..]), None => String::new() }
}

/// Where DirectWave looks for a zone's sample when its saved path does not exist.
pub fn find_zone_sample(saved_path: &str, program_file: &str, a: &dyn Access) -> String {
    if saved_path.is_empty() { return String::new(); }
    let roots = a.roots();
    let mut saved = saved_path.to_string();
    if lower(&saved[..saved.len().min(13)]) == "%userprofile%" && !roots.home.is_empty() {
        saved = format!("{}{}", roots.home, &saved[13..]);
    }
    let resolved = resolve_fl_path(&saved, &roots);
    if file_exists(a, &resolved) { return resolved; }
    if file_exists(a, saved_path) { return saved_path.to_string(); }
    let name = file_name_of(saved_path);
    if name.is_empty() || program_file.is_empty() { return String::new(); }
    let found = |p: &str| -> String {
        if file_exists(a, p) { return p.to_string(); }
        if a.separator() == '/' {
            let q = existing_path_ignoring_case(p);
            if q != p && file_exists(a, &q) { return q; }
        }
        String::new()
    };
    let p = found(&join(&without_extension(program_file), &name, a.separator()));
    if !p.is_empty() { return p; }
    let folder = folder_of(program_file);
    let p = found(&join(&folder, &name, a.separator()));
    if !p.is_empty() { return p; }
    let saved_folder = file_name_of(&folder_of(saved_path));
    if !saved_folder.is_empty() {
        let p = found(&join(&join(&folder, &saved_folder, a.separator()), &name, a.separator()));
        if !p.is_empty() { return p; }
    }
    let p = a.find_below(&folder, &name);
    if file_exists(a, &p) { return p; }
    if !roots.shared_data.is_empty() {
        let dir = join(&join(&roots.shared_data, "DirectWave", a.separator()), "", a.separator());
        let p = a.find_below(dir.trim_end_matches(['\\', '/']), &name);
        if file_exists(a, &p) { return p; }
    }
    String::new()
}

pub fn handles(extension: &str) -> bool {
    matches!(lower(extension).as_str(), "dwp" | "dwb" | "gig" | "nki")
}
pub fn opens_as_program(extension: &str) -> bool {
    let e = lower(extension);
    handles(&e) || e == "sf2" || e == "sf3"
}

// ------------------------------------------------------------------------------------------------ WAV writing / probing
/// A 16/24-bit PCM or 32-bit float WAV (`bits` 8, 16, 24, 32 = PCM, -32 = float).
pub fn wav_file(data: &[u8], channels: i32, bits: i32, rate: f64, loop_start: i64, loop_end: i64, root: i32) -> Vec<u8> {
    let is_float = bits == -32;
    let bytes_per_sample = (if is_float { 32 } else { bits }) / 8;
    if !(1..=8).contains(&channels) || !(1..=4).contains(&bytes_per_sample) || !(1000.0..=768000.0).contains(&rate) {
        return Vec::new();
    }
    let block = (channels * bytes_per_sample) as usize;
    let bytes = data.len() - data.len() % block;
    let smpl = loop_end > loop_start && loop_start >= 0;
    if bytes > 0xFFFF_FF00usize - 200 { return Vec::new(); }
    let mut o = Out::new();
    o.put(b"RIFF");
    let riff_at = o.b.len();
    o.u32(0);
    o.put(b"WAVEfmt ");
    o.u32(16);
    o.u16(if is_float { 3 } else { 1 });
    o.u16(channels as u16);
    let r = rate.round() as u32;
    o.u32(r); o.u32(r * block as u32); o.u16(block as u16); o.u16((bytes_per_sample * 8) as u16);
    if smpl || root >= 0 {
        o.put(b"smpl");
        o.u32((36 + if smpl { 24 } else { 0 }) as u32);
        o.u32(0); o.u32(0);
        o.u32((1.0e9 / rate).round() as u32);
        o.u32((if root < 0 { 60 } else { root }).clamp(0, 127) as u32);
        o.u32(0); o.u32(0); o.u32(0);
        o.u32(if smpl { 1 } else { 0 });
        o.u32(0);
        if smpl {
            o.u32(0); o.u32(0);
            o.u32(loop_start as u32); o.u32((loop_end - 1) as u32);
            o.u32(0); o.u32(0);
        }
    }
    o.put(b"data");
    o.u32(bytes as u32);
    o.put(&data[..bytes]);
    if bytes & 1 == 1 { o.u8(0); }
    let total = (o.b.len() - 8) as u32;
    o.b[riff_at..riff_at + 4].copy_from_slice(&total.to_le_bytes());
    o.b
}

fn probe_format(h: &[u8], file_size: u64, z: &mut Zone) -> bool {
    let le16 = |o: usize| -> i32 { if o + 2 <= h.len() { (h[o] as i32) | ((h[o + 1] as i32) << 8) } else { 0 } };
    let be16 = |o: usize| -> i32 { if o + 2 <= h.len() { ((h[o] as i32) << 8) | h[o + 1] as i32 } else { 0 } };
    let be32 = |o: usize| -> u32 { if o + 4 <= h.len() { ((h[o] as u32) << 24) | ((h[o + 1] as u32) << 16) | ((h[o + 2] as u32) << 8) | h[o + 3] as u32 } else { 0 } };
    let le32 = |o: usize| -> u32 { if o + 4 <= h.len() { u32::from_le_bytes(h[o..o + 4].try_into().unwrap()) } else { 0 } };
    // NCW header (Kontakt compressed wave): 20-byte header with channels/bits/rate/frames
    if h.len() >= 20 && crate::ncw::is_ncw(h) {
        z.channels = le16(8); z.bits = le16(10); z.rate = le32(12) as f64; z.frames = le32(16) as i64;
        return z.channels > 0 && z.frames > 0;
    }
    if h.len() >= 12 && &h[0..4] == b"RIFF" && &h[8..12] == b"WAVE" {
        let (mut channels, mut bits, mut rate) = (0i32, 0i32, 0.0f64);
        let mut at = 12usize;
        while at + 8 <= h.len() {
            let size = le32(at + 4) as usize;
            if &h[at..at + 4] == b"fmt " && at + 24 <= h.len() {
                channels = le16(at + 10); rate = le32(at + 12) as f64; bits = le16(at + 22);
            } else if &h[at..at + 4] == b"data" {
                let block = (channels * bits / 8).max(1) as u64;
                let avail = if file_size > (at + 8) as u64 { file_size - (at + 8) as u64 } else { size as u64 };
                let bytes = (size as u64).min(avail);
                if channels <= 0 || bits <= 0 { return false; }
                z.channels = channels; z.bits = if bits == 16 || bits == 8 { 16 } else { 32 };
                z.rate = rate; z.frames = (bytes / block) as i64;
                return z.frames > 0;
            }
            at += 8 + size + (size & 1);
        }
        return false;
    }
    if h.len() >= 12 && &h[0..4] == b"FORM" && (&h[8..12] == b"AIFF" || &h[8..12] == b"AIFC") {
        let mut at = 12usize;
        while at + 8 <= h.len() {
            let size = be32(at + 4) as usize;
            if &h[at..at + 4] == b"COMM" && at + 26 <= h.len() {
                z.channels = be16(at + 8);
                z.frames = be32(at + 10) as i64;
                z.bits = if be16(at + 14) == 16 { 16 } else { 32 };
                let exponent = (be16(at + 16) & 0x7FFF) - 16383;
                let mantissa = be32(at + 18) as f64 * 4294967296.0 + be32(at + 22) as f64;
                z.rate = mantissa * 2f64.powi(exponent - 63);
                return z.channels > 0 && z.frames > 0;
            }
            at += 8 + size + (size & 1);
        }
    }
    false
}

/// Stores zones' embedded audio through `save_wav`, dropping zones without a path; false (+error) when none left.
pub fn store_samples(program: &mut Program, a: &dyn Access, report: &mut Report) -> bool {
    for z in &mut program.zones {
        if z.frames <= 0 && !z.path.is_empty() && z.wav.is_empty() {
            let mut probe = Zone::default();
            if probe_format(&a.read(&z.path, 4096), a.size(&z.path), &mut probe) {
                z.frames = probe.frames;
                z.channels = probe.channels.clamp(1, 2);
                z.bits = probe.bits;
                z.rate = if probe.rate > 0.0 { probe.rate } else { 44100.0 };
            }
        }
    }
    if report.name.is_empty() { report.name = program.name.clone(); }
    let mut failed = 0;
    for (i, z) in program.zones.iter_mut().enumerate() {
        if z.path.is_empty() && !z.wav.is_empty() {
            let base = if program.name.is_empty() { "sample".to_string() } else { program.name.clone() };
            let nm = format!("{base} {}", if z.name.is_empty() { (i + 1).to_string() } else { z.name.clone() });
            z.path = a.save_wav(&z.wav, &nm);
            if z.path.is_empty() { failed += 1; }
        }
        z.wav.clear(); z.wav.shrink_to_fit();
    }
    if failed > 0 { report.skipped.push(format!("{failed} sample(s) could not be written to disk")); }
    program.zones.retain(|z| !z.path.is_empty());
    if program.zones.is_empty() {
        if report.error.is_empty() { report.error = "The instrument has no zone LYNX SHARE can play.".into(); }
        return false;
    }
    true
}

fn from_state(state: &[u8], program_file: &str, name: &str, a: &dyn Access, report: &mut Report) -> Option<ChannelDef> {
    let st = directwave::parse_state(state)?;
    let prog = directwave::played_program(&st)?.clone();
    report.name = prog.name.clone();
    let missing = std::cell::Cell::new(0i32);
    let existing = |saved: &str| -> String {
        let found = if program_file.is_empty() {
            if file_exists(a, saved) { saved.to_string() } else { String::new() }
        } else { find_zone_sample(saved, program_file, a) };
        if found.is_empty() { missing.set(missing.get() + 1); }
        found
    };
    let read_file = |p: &str| a.read(p, 1 << 16);
    let save_embedded = |wav: &[u8], nm: &str| a.save_wav(wav, nm);
    let mut def = ChannelDef::default();
    def.name = if prog.name.is_empty() { name.to_string() } else { prog.name.clone() };
    if !directwave::import_channel(&mut def, state, &existing, &read_file, &save_embedded) {
        report.missing_samples = prog.zones.len() as i32;
        report.error = "None of the program's samples was found.".into();
        return None;
    }
    report.zones = def.zones.len() as i32;
    report.missing_samples = missing.get();
    if missing.get() > 0 {
        report.skipped.push(format!("{} sample file(s) not found (those zones stay silent)", missing.get()));
    }
    Some(def)
}

pub fn instrument_names(path: &str, a: &dyn Access) -> Vec<String> {
    match extension_of(path).as_str() {
        "gig" => crate::gigfile::instrument_names(path, a),
        "sf2" | "sf3" => crate::soundfont_program::preset_names(path, a),
        _ => vec![file_name_of(&without_extension(path))],
    }
}

pub fn read_program(path: &str, a: &dyn Access, report: &mut Report, instrument: i32) -> Option<Program> {
    match extension_of(path).as_str() {
        "gig" => { report.format = "GigaStudio".into(); crate::gigfile::read_instrument(path, a, instrument, report) }
        "sf2" | "sf3" => crate::soundfont_program::read_preset(path, a, instrument, report),
        "nki" => { report.format = "Kontakt".into(); crate::kontaktfile::read_instrument(path, a, report) }
        _ => { report.error = "This file type is not a sampler instrument LYNX SHARE imports.".into(); None }
    }
}

pub fn program_state(mut program: Program, a: &dyn Access, report: &mut Report) -> Option<Vec<u8>> {
    if !store_samples(&mut program, a, report) { return None; }
    report.zones = program.zones.len() as i32;
    Some(build_state(&program))
}

pub fn import_program(mut program: Program, a: &dyn Access, report: &mut Report) -> Option<ChannelDef> {
    if !store_samples(&mut program, a, report) { return None; }
    let state = build_state(&program);
    let name = program.name.clone();
    from_state(&state, "", &name, a, report)
}

pub fn import_file(path: &str, a: &dyn Access, report: &mut Report, instrument: i32) -> Option<ChannelDef> {
    let ext = extension_of(path);
    let base = file_name_of(&without_extension(path));
    if ext == "dwp" || ext == "dwb" {
        report.format = if ext == "dwp" { "DirectWave program".into() } else { "DirectWave bank".into() };
        report.instruments = 1;
        let bytes = a.read(path, 512 << 20);
        let Some(state) = state_of_file(&bytes) else {
            report.error = if bytes.is_empty() { "The file could not be read.".into() } else { "This is not a DirectWave file LYNX SHARE can read.".into() };
            return None;
        };
        return from_state(&state, path, &base, a, report);
    }
    let program = read_program(path, a, report, instrument)?;
    import_program(program, a, report)
}

// ------------------------------------------------------------------------------------------------ FLP wiring
// `lynx-formats`' FlpImport keeps a DirectWave channel's FL state bytes under "fl_state" and its plugin
// name under "fl_plugin"; the C++ importer hands the same bytes to dw::importChannel. This turns every
// such channel of an imported FLP (MemoryProject) into a playable DirectWave ChannelDef, resolving the
// zones' samples through `existing` (the host's file search) and storing embedded audio via `save_wav`.

/// All DirectWave channels of an imported FLP project, as ChannelDefs (channels without a usable sample drop out).
pub fn flp_directwave_channels(project: &lynx_formats::model::MemoryProject, a: &dyn Access) -> Vec<ChannelDef> {
    let mut out = Vec::new();
    for ch in &project.channels {
        let Some(inst_id) = ch.instrument else { continue };
        let Some(inst) = project.instruments.get(inst_id) else { continue };
        if !inst.parameters.get("fl_plugin").is_some_and(|v| matches!(v, lynx_formats::model::ParamValue::Text(t) if t == "DirectWave")) {
            continue;
        }
        let Some(lynx_formats::model::ParamValue::Bytes(state)) = inst.parameters.get("fl_state") else { continue };
        let mut def = ChannelDef::default();
        def.name = ch.name.clone();
        let existing = |p: &str| -> String {
            let direct = resolve_fl_path(p, &a.roots());
            if file_exists(a, &direct) { return direct; }
            if file_exists(a, p) { return p.to_string(); }
            let nm = file_name_of(p);
            let below = a.find_below("", &nm);
            if file_exists(a, &below) { return below; }
            String::new()
        };
        let read_file = |p: &str| a.read(p, 1 << 16);
        let save_embedded = |wav: &[u8], nm: &str| a.save_wav(wav, nm);
        if directwave::import_channel(&mut def, state, &existing, &read_file, &save_embedded) {
            out.push(def);
        }
    }
    out
}

/// Convenience: parse FLP bytes with lynx-formats, import them, and return its DirectWave channels.
pub fn flp_bytes_directwave_channels(bytes: &[u8], a: &dyn Access) -> Result<(Vec<ChannelDef>, lynx_formats::flp_import::FlpImportReport), String> {
    let project = lynx_formats::flp::parse_project(bytes, false).map_err(|e| format!("{e:?}"))?;
    let (memory, report) = lynx_formats::flp_import::import_flp(&project, &lynx_formats::flp_import::FlpImportOptions::default());
    Ok((flp_directwave_channels(&memory, a), report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct Mem { files: RefCell<HashMap<String, Vec<u8>>>, saved: RefCell<i32> }
    impl Access for Mem {
        fn exists(&self, p: &str) -> bool { self.files.borrow().contains_key(p) }
        fn read(&self, p: &str, limit: usize) -> Vec<u8> {
            self.files.borrow().get(p).map(|v| v[..v.len().min(limit)].to_vec()).unwrap_or_default()
        }
        fn read_at(&self, p: &str, at: u64, n: usize) -> Vec<u8> {
            let f = self.files.borrow();
            match f.get(p) { Some(v) if (at as usize) + n <= v.len() => v[at as usize..at as usize + n].to_vec(), _ => Vec::new() }
        }
        fn size(&self, p: &str) -> u64 { self.files.borrow().get(p).map_or(0, |v| v.len() as u64) }
        fn save_wav(&self, wav: &[u8], name: &str) -> String {
            let mut s = self.saved.borrow_mut(); *s += 1;
            let p = format!("/cache/{name}-{}.wav", *s);
            self.files.borrow_mut().insert(p.clone(), wav.to_vec());
            p
        }
        fn separator(&self) -> char { '/' }
        fn find_below(&self, folder: &str, file_name: &str) -> String {
            let prefix = if folder.ends_with('/') { folder.to_string() } else { format!("{folder}/") };
            self.files.borrow().keys().find(|p| p.starts_with(&prefix) && file_name_of(p) == file_name).cloned().unwrap_or_default()
        }
        fn roots(&self) -> FlPathRoots { FlPathRoots { shared_data: "/docs/Image-Line/".into(), ..Default::default() } }
    }
    fn mem() -> Mem { Mem { files: RefCell::new(HashMap::new()), saved: RefCell::new(0) } }

    #[test]
    fn build_state_round_trips_through_directwave_parser() {
        let mut z = Zone::default();
        z.path = "/s/a.wav".into(); z.name = "a.wav".into(); z.frames = 1000; z.loop_mode = 2;
        z.loop_start = 10; z.loop_end = 500; z.root = 48; z.gain_db = -6.0; z.pan = -0.5;
        z.attack = 0.01; z.decay = 0.2; z.sustain = 0.8; z.release = 0.1;
        z.trigger = 1; z.release_decay = 0.05;
        let prog = Program { name: "Piano".into(), zones: vec![z], groups: vec![Group { index: 1, mode: 1 }] };
        let state = build_state(&prog);
        let st = directwave::parse_state(&state).unwrap();
        let p = directwave::played_program(&st).unwrap();
        assert_eq!(p.name, "Piano");
        let z = &p.zones[0];
        assert_eq!((z.path.as_str(), z.root, z.loop_a, z.loop_b, z.trigger), ("/s/a.wav", 48, 10, 500, 1));
        assert!(z.gain > 0.49 && z.gain < 0.51, "gain {}", z.gain);
        assert_eq!(st.programs[0].groups[1].mode, 1);
        // the built state is a valid .dwp body too
        let mut file = b"DwPr".to_vec();
        file.extend_from_slice(&38u32.to_le_bytes());
        file.extend_from_slice(&state[4..]);
        assert!(state_of_file(&file).is_some());
        assert!(state_of_file(b"junk").is_none());
        for n in 0..file.len() { let _ = state_of_file(&file[..n]); }
    }

    #[test]
    fn wav_file_and_probe_and_find() {
        let pcm: Vec<u8> = (0..100i16).flat_map(|v| v.to_le_bytes()).collect();
        let wav = wav_file(&pcm, 1, 16, 44100.0, 10, 50, 60);
        assert!(wav.starts_with(b"RIFF") && wav.len() > 44);
        let mut z = Zone::default();
        assert!(probe_format(&wav, wav.len() as u64, &mut z));
        assert_eq!((z.frames, z.channels, z.bits), (100, 1, 16));
        assert!(!probe_format(b"nope", 4, &mut z));
        let m = mem();
        m.files.borrow_mut().insert("/docs/Image-Line/DirectWave/n.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("%ILSharedData%\\DirectWave\\n.wav", "/prog/x.dwp", &m), "/docs/Image-Line/DirectWave/n.wav");
        m.files.borrow_mut().insert("/prog/n.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("gone\\n.wav", "/prog/x.dwp", &m), "/prog/n.wav");
        assert_eq!(resolve_fl_path("%ILSharedData%\\a.wav", &m.roots()), "/docs/Image-Line/\\a.wav");
    }

    #[test]
    fn import_program_stores_and_drops() {
        let m = mem();
        let pcm = vec![0u8; 200];
        let mut z = Zone::default();
        z.wav = wav_file(&pcm, 1, 16, 44100.0, -1, -1, -1);
        z.frames = 100;
        let mut prog = Program { name: "P".into(), zones: vec![z], groups: vec![] };
        let mut rep = Report::default();
        assert!(store_samples(&mut prog, &m, &mut rep));
        assert!(prog.zones[0].path.starts_with("/cache/"));
        assert!(prog.zones[0].wav.is_empty());
        let mut empty = Program::default();
        assert!(!store_samples(&mut empty, &m, &mut rep));
        assert!(handles("dwp") && handles("GIG") && !handles("sf2") && opens_as_program("sf2"));
    }

    #[test]
    fn path_helpers_match_the_cpp() {
        assert_eq!(without_extension("a/b.c"), "a/b");
        assert_eq!(without_extension("a.b/c"), "a.b/c"); // a dot in a folder is not an extension
        assert_eq!(without_extension("noext"), "noext");
        assert_eq!(without_extension("/x/.hidden"), "/x/");
        assert_eq!(folder_of("a/b"), "a");
        assert_eq!(folder_of("/b"), "");
        assert_eq!(folder_of("b"), "");
        assert_eq!(folder_of("a\\b/c"), "a\\b");
        assert_eq!(join("", "n", '/'), "n");
        assert_eq!(join("a/", "n", '\\'), "a/n");
        assert_eq!(join("a\\", "n", '/'), "a\\n");
        assert_eq!(join("a", "n", '/'), "a/n");
        assert_eq!(file_name_of("a/b\\c.wav"), "c.wav");
        assert_eq!(file_name_of("a/b/"), "");
        assert_eq!(file_name_of("c.wav"), "c.wav");
        assert_eq!(extension_of("A/B.WAV"), "wav");
        assert_eq!(extension_of("a.b/c"), "");
        assert_eq!(extension_of(".hidden"), "hidden");
        assert_eq!(extension_of("a."), "");
        assert!(handles("DWP") && handles("nki") && !handles("sf2"));
        assert!(opens_as_program("SF2") && opens_as_program("sf3") && opens_as_program("gig"));
        assert!(!opens_as_program("wav"));
    }

    #[test]
    fn wav_file_edges_and_probing() {
        // an empty payload is still a valid WAV
        let w = wav_file(&[], 1, 16, 44100.0, -1, -1, -1);
        assert_eq!(w.len(), 44);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 0);
        // invalid channels / bits / rate give nothing
        for (ch, bits, rate) in [(0, 16, 44100.0), (9, 16, 44100.0), (1, 0, 44100.0), (1, 40, 44100.0), (1, 16, 999.0), (1, 16, 768001.0)] {
            assert!(wav_file(&[0; 8], ch, bits, rate, -1, -1, -1).is_empty(), "{ch} {bits} {rate}");
        }
        // 8-bit odd payload: padded to even, data size keeps the odd length
        let w = wav_file(&[1, 2, 3], 1, 8, 44100.0, -1, -1, -1);
        assert_eq!(w.len(), 44 + 3 + 1);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 3);
        assert_eq!(w[47], 0);
        // the smpl chunk: root only, then a loop (end inclusive)
        let w = wav_file(&[0; 2], 1, 16, 44100.0, -1, -1, 200);
        assert_eq!(&w[36..40], b"smpl");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 36);
        assert_eq!(u32::from_le_bytes(w[56..60].try_into().unwrap()), 127);
        let w = wav_file(&[0; 2], 1, 16, 44100.0, 10, 50, 60);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 60);
        assert_eq!(u32::from_le_bytes(w[72..76].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(w[88..92].try_into().unwrap()), 10);
        assert_eq!(u32::from_le_bytes(w[92..96].try_into().unwrap()), 49);

        // probe a real WAV: 8-bit stays 16-bit in the plugin, 24-bit becomes 32-bit
        let mut z = Zone::default();
        let w = wav_file(&[0; 10], 1, 8, 44100.0, -1, -1, -1);
        assert!(probe_format(&w, w.len() as u64, &mut z));
        assert_eq!((z.frames, z.channels, z.bits), (10, 1, 16));
        let w = wav_file(&[0; 9], 1, 24, 48000.0, -1, -1, -1);
        assert!(probe_format(&w, w.len() as u64, &mut z));
        assert_eq!((z.frames, z.bits, z.rate as i32), (3, 32, 48000));
        // the data chunk is bounded by the file size when it is smaller than the header says
        let w = wav_file(&[0; 2], 1, 16, 44100.0, -1, -1, -1);
        assert!(!probe_format(&w, 45, &mut z)); // one byte of PCM
        assert!(probe_format(&w, 46, &mut z)); // both
        // NCW: needs the 120-byte header and positive channels / frames
        let mut ncw = vec![0u8; 120];
        ncw[..8].copy_from_slice(&[0x01, 0xA8, 0x9E, 0xD6, 0x31, 0x01, 0x00, 0x00]);
        ncw[8..10].copy_from_slice(&1u16.to_le_bytes());
        ncw[10..12].copy_from_slice(&16u16.to_le_bytes());
        ncw[12..16].copy_from_slice(&44100u32.to_le_bytes());
        ncw[16..20].copy_from_slice(&100u32.to_le_bytes());
        assert!(probe_format(&ncw, ncw.len() as u64, &mut z));
        assert_eq!((z.channels, z.bits, z.frames), (1, 16, 100));
        ncw[16..20].copy_from_slice(&0u32.to_le_bytes());
        assert!(!probe_format(&ncw, ncw.len() as u64, &mut z));
        assert!(!probe_format(&ncw[..20], 20, &mut z));
    }

    #[test]
    fn aiff_probe_and_state_file_checks() {
        fn be16(v: u16) -> [u8; 2] { v.to_be_bytes() }
        fn be32(v: u32) -> [u8; 4] { v.to_be_bytes() }
        // FORM AIFF with one COMM chunk: 2 channels, 1000 frames, 16 bits, 44100 Hz (80-bit extended)
        let mut comm = Vec::new();
        comm.extend_from_slice(b"COMM");
        comm.extend_from_slice(&be32(18));
        comm.extend_from_slice(&be16(2));
        comm.extend_from_slice(&be32(1000));
        comm.extend_from_slice(&be16(16));
        comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
        let mut aiff = b"FORM".to_vec();
        aiff.extend_from_slice(&be32((4 + comm.len()) as u32));
        aiff.extend_from_slice(b"AIFF");
        aiff.extend_from_slice(&comm);
        let mut z = Zone::default();
        assert!(probe_format(&aiff, aiff.len() as u64, &mut z));
        assert_eq!((z.channels, z.frames, z.bits), (2, 1000, 16));
        assert!((z.rate - 44100.0).abs() < 1e-6);
        aiff[26..28].copy_from_slice(&be16(24)); // COMM bit depth 24 -> 32
        assert!(probe_format(&aiff, aiff.len() as u64, &mut z));
        assert_eq!(z.bits, 32);
        // .dwp/.dwb wrapping: magic + version 36..38
        let state = build_state(&Program { name: "P".into(), zones: vec![Zone { path: "/s/a.wav".into(), ..Default::default() }], groups: vec![] });
        let mut file = b"DwBk".to_vec();
        file.extend_from_slice(&36u32.to_le_bytes());
        file.extend_from_slice(&state[4..]);
        assert!(state_of_file(&file).is_some());
        assert!(state_of_file(b"DwPr").is_none());
        assert!(state_of_file(b"XwPr\x26\0\0\0").is_none());
        let mut bad = b"DwPr".to_vec();
        bad.extend_from_slice(&38u32.to_le_bytes());
        bad.extend_from_slice(&[1, 2, 3]); // a tail shorter than a chunk header is ignored
        assert!(state_of_file(&bad).is_some());
        let mut short = b"DwPr".to_vec();
        short.extend_from_slice(&38u32.to_le_bytes());
        short.extend_from_slice(&1u32.to_le_bytes());
        short.extend_from_slice(&100u64.to_le_bytes()); // a chunk longer than the file
        assert!(state_of_file(&short).is_none());
    }

    #[test]
    fn find_zone_sample_fallbacks() {
        let m = mem();
        assert_eq!(find_zone_sample("", "/p/x.dwp", &m), "");
        assert_eq!(find_zone_sample("gone.wav", "", &m), "");
        // %USERPROFILE% is replaced from the roots
        let roots = FlPathRoots { home: "/home/u".into(), ..Default::default() };
        assert_eq!(resolve_fl_path("%USERPROFILE%\\a.wav", &roots), "/home/u\\a.wav");
        // DirectWave's folder named after the program
        m.files.borrow_mut().insert("/prog/x/n.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("gone\\n.wav", "/prog/x.dwp", &m), "/prog/x/n.wav");
        // the saved path's own folder, inside the program's folder
        m.files.borrow_mut().insert("/prog/dir/m.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("old/dir/m.wav", "/prog/x.dwp", &m), "/prog/dir/m.wav");
        // below the program's folder, then DirectWave's shared content library
        m.files.borrow_mut().insert("/prog/deep/q.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("none\\q.wav", "/prog/x.dwp", &m), "/prog/deep/q.wav");
        let m2 = mem();
        m2.files.borrow_mut().insert("/docs/Image-Line/DirectWave/n.wav".into(), vec![0]);
        assert_eq!(find_zone_sample("none\\n.wav", "/prog/x.dwp", &m2), "/docs/Image-Line/DirectWave/n.wav");
    }

    #[test]
    fn store_samples_probes_a_path_and_fills_the_zone() {
        let m = mem();
        let wav = wav_file(&[0; 20], 2, 16, 48000.0, -1, -1, -1);
        m.files.borrow_mut().insert("/s/x.wav".into(), wav);
        let mut prog = Program {
            name: "P".into(),
            zones: vec![Zone { path: "/s/x.wav".into(), frames: 0, wav: Vec::new(), ..Default::default() }],
            groups: vec![],
        };
        let mut rep = Report::default();
        assert!(store_samples(&mut prog, &m, &mut rep));
        assert_eq!((prog.zones[0].frames, prog.zones[0].channels, prog.zones[0].bits, prog.zones[0].rate as i32), (5, 2, 16, 48000));
        assert!(prog.zones[0].wav.is_empty());
    }

    #[test]
    fn flp_wiring_finds_directwave_channel() {
        use lynx_formats::model::*;
        let mut m = mem();
        // a minimal DW state with one zone pointing at /s/a.wav; build it through build_state
        let mut z = Zone { path: "/s/a.wav".into(), frames: 100, ..Default::default() };
        let state = build_state(&Program { name: "P".into(), zones: vec![z.clone()], groups: vec![] });
        z.path = String::new();
        m.files.borrow_mut().insert("/s/a.wav".into(), wav_file(&[0u8; 200], 1, 16, 44100.0, -1, -1, -1));
        let mut project = MemoryProject::new();
        project.instruments.push(InstrumentInfo {
            name: "DW".into(), kind: "directwave".into(), zones: vec![],
            preset: None, volume_envelope: None, panning_envelope: None,
            parameters: BTreeMap::from([
                ("fl_plugin".into(), ParamValue::Text("DirectWave".into())),
                ("fl_state".into(), ParamValue::Bytes(state)),
            ]),
        });
        project.channels.push(ChannelInfo { name: "DW chan".into(), instrument: Some(0), ..Default::default() });
        let defs = flp_directwave_channels(&project, &m);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].zones[0].path, "/s/a.wav");
        assert_eq!(defs[0].zones.len(), 1);
    }
}

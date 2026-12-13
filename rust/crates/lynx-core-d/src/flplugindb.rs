//! FL Studio integration, read-only: what FL Studio already knows about the plugins on this PC and
//! where a project's samples moved to. Port of `src/core/FlPluginDb.cpp`.

use std::collections::BTreeMap;

use lynx_core::song::channel::{ForeignPlugin, ForeignPluginFormat};
use lynx_formats::flp::{EventReader, Project};

use crate::flpaths::{resolve_fl_path, FlPathRoots};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlPluginDbEntry {
    pub name: String,
    pub vendor: String,
    pub path: String,   // the plugin binary FL loads (.dll, .vst3, .clap)
    pub source: String, // the database file this came from (diagnostics)
    pub format: ForeignPluginFormat,
    pub role: i32, // 0 unknown, 1 effect, 2 generator (FL's ps_file_type)
    pub class_id: [u8; 16],
    pub has_class_id: bool,
    pub clap_id: String,
    pub vst2_id: u32,
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

// backslashes, lower case, no trailing separator: two spellings of one Windows path compare equal
fn path_key(s: &str) -> String {
    let mut s = s.replace('/', "\\");
    while s.ends_with('\\') {
        s.pop();
    }
    lower(&s)
}

fn file_name(path: &str) -> &str {
    match path.rfind(['\\', '/']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn stem(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(0) | None => name.to_string(),
        Some(i) => name[..i].to_string(),
    }
}

fn parent_of(path: &str) -> String {
    match path.rfind(['\\', '/']) {
        Some(i) => path[..i].to_string(),
        None => String::new(),
    }
}

fn ends_with(s: &str, tail: &str) -> bool {
    s.len() >= tail.len() && s.ends_with(tail)
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

fn hex_digit(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        _ => -1,
    }
}

// "{01234567-89AB-...}" or 32 hex digits → 16 bytes in the order written
fn parse_guid(text: &str, out: &mut [u8; 16]) -> bool {
    let mut hex = String::new();
    for &c in text.as_bytes() {
        if hex_digit(c) >= 0 {
            hex.push(c as char);
        } else if c != b'{' && c != b'}' && c != b'-' && c != b' ' {
            return false;
        }
    }
    if hex.len() != 32 {
        return false;
    }
    for i in 0..16 {
        out[i] = (hex_digit(hex.as_bytes()[2 * i]) * 16 + hex_digit(hex.as_bytes()[2 * i + 1])) as u8;
    }
    out.iter().any(|&b| b != 0)
}

// the same GUID in COM memory order (first three fields little-endian)
fn com_order(g: &[u8; 16]) -> [u8; 16] {
    let mut c = *g;
    c.swap(0, 3);
    c.swap(1, 2);
    c.swap(4, 5);
    c.swap(6, 7);
    c
}

fn is_plugin_binary(value: &str) -> bool {
    plugin_format_from_path(value) != ForeignPluginFormat::None && value.contains(['\\', '/'])
}

pub fn plugin_format_from_path(path: &str) -> ForeignPluginFormat {
    let p = lower(trim(path));
    if ends_with(&p, ".vst3") {
        ForeignPluginFormat::Vst3
    } else if ends_with(&p, ".clap") {
        ForeignPluginFormat::Clap
    } else if ends_with(&p, ".dll") {
        ForeignPluginFormat::Vst2
    } else {
        ForeignPluginFormat::None
    }
}

pub fn plugin_name_key(name: &str) -> String {
    let mut key: String = lower(name).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    // architecture / format suffixes FL and vendors append to file names
    loop {
        let mut again = false;
        for suffix in ["x64", "x8664", "64bit", "64", "vst3", "vst", "clap"] {
            if key.len() > suffix.len() + 2 && ends_with(&key, suffix) {
                key.truncate(key.len() - suffix.len());
                again = true;
            }
        }
        if !again {
            break;
        }
    }
    key
}

pub fn parse_fl_plugin_nfo(text: &str, source_path: &str) -> Vec<FlPluginDbEntry> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        values.insert(lower(trim(&line[..eq])), trim(&line[eq + 1..]).to_string());
    }

    let folder = path_key(source_path);
    let folder_role = if folder.contains("\\generators\\") {
        2
    } else if folder.contains("\\effects\\") {
        1
    } else {
        0
    };

    // indexed keys: ps_file_<field>_<N>
    let mut files: BTreeMap<i32, BTreeMap<String, String>> = BTreeMap::new();
    for (key, value) in &values {
        if !key.starts_with("ps_file_") { continue; }
        let Some(under) = key.rfind('_') else { continue };
        let index = &key[under + 1..];
        if index.is_empty() || !index.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(n) = index.parse::<i32>() else { continue };
        let field = &key[8..under];
        files.entry(n).or_default().insert(field.to_string(), value.clone());
    }

    let mut out = Vec::new();
    for (_, fields) in files {
        let mut e = FlPluginDbEntry::default();
        // the binary: any *name* field holding a plugin path
        for field in ["filename", "name", "path"] {
            if let Some(v) = fields.get(field) {
                if is_plugin_binary(v) {
                    e.path = v.clone();
                    break;
                }
            }
        }
        if e.path.is_empty() {
            for (field, value) in &fields {
                if field.contains("name") && is_plugin_binary(value) {
                    e.path = value.clone();
                    break;
                }
            }
        }
        if e.path.is_empty() {
            continue;
        }

        e.format = plugin_format_from_path(&e.path);
        e.source = source_path.to_string();
        e.vendor = fields.get("vendorname").cloned().unwrap_or_default();
        let plugin_name = fields.get("pluginname").cloned().unwrap_or_default();
        e.name = if !plugin_name.is_empty() { plugin_name } else { values.get("ps_name").cloned().unwrap_or_default() };
        if e.name.is_empty() {
            e.name = stem(&e.path);
        }
        let kind = fields.get("type").cloned().unwrap_or_default();
        e.role = if kind == "1" {
            1
        } else if kind == "2" {
            2
        } else {
            folder_role
        };
        if let Some(guid) = fields.get("guid") {
            e.has_class_id = parse_guid(guid, &mut e.class_id);
        }
        if let Some(m) = fields.get("magic") {
            if !m.is_empty() {
                let bytes = m.as_bytes();
                if bytes.len() == 4 {
                    e.vst2_id = ((bytes[0] as u32) << 24)
                        | ((bytes[1] as u32) << 16)
                        | ((bytes[2] as u32) << 8)
                        | bytes[3] as u32;
                } else if bytes.iter().all(|c| c.is_ascii_digit()) && bytes.len() <= 10 {
                    e.vst2_id = m.parse().unwrap_or(0);
                }
            }
        }
        out.push(e);
    }
    out
}

pub fn parse_fl_plugin_fst(bytes: &[u8], out: &mut FlPluginDbEntry) -> bool {
    let Ok(mut reader) = EventReader::new(bytes) else { return false };
    while let Ok(Some(event)) = reader.next() {
        if event.id != 0xD5 || event.data.len() < 16 {
            continue;
        }
        let mut plugin = ForeignPlugin::default();
        if !crate::flwrapper::parse_fl_wrapper(event.data, &mut plugin)
            || plugin.format == ForeignPluginFormat::None
            || plugin.format == ForeignPluginFormat::Other
        {
            continue;
        }
        out.name = plugin.name;
        out.path = plugin.path;
        out.format = plugin.format;
        out.class_id = plugin.class_id;
        out.has_class_id = plugin.has_class_id;
        out.clap_id = plugin.clap_id;
        out.vst2_id = plugin.vst2_id;
        return !out.name.is_empty() || !out.path.is_empty();
    }
    false
}

#[derive(Clone, Debug, Default)]
pub struct FlPluginDb {
    list: Vec<FlPluginDbEntry>,
}

impl FlPluginDb {
    // Adds an entry; an entry for a path already known fills in what the earlier one lacked.
    pub fn add(&mut self, entry: &FlPluginDbEntry) {
        if entry.path.is_empty() && entry.name.is_empty() {
            return;
        }
        let key = path_key(&entry.path);
        for e in &mut self.list {
            if !key.is_empty()
                && path_key(&e.path) == key
                && (e.name.is_empty() || entry.name.is_empty() || plugin_name_key(&e.name) == plugin_name_key(&entry.name))
            {
                if e.vendor.is_empty() {
                    e.vendor = entry.vendor.clone();
                }
                if e.role == 0 {
                    e.role = entry.role;
                }
                if !e.has_class_id && entry.has_class_id {
                    e.class_id = entry.class_id;
                    e.has_class_id = true;
                }
                if e.clap_id.is_empty() {
                    e.clap_id = entry.clap_id.clone();
                }
                if e.vst2_id == 0 {
                    e.vst2_id = entry.vst2_id;
                }
                if e.name.is_empty() {
                    e.name = entry.name.clone();
                }
                return;
            }
        }
        self.list.push(entry.clone());
    }

    pub fn entries(&self) -> &[FlPluginDbEntry] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    // The entry for a project's plugin: by VST3 class ID, CLAP id or VST2 id; then by the saved file
    // path; then by name (preferring the project's format and the same role).
    pub fn match_plugin(&self, plugin: &ForeignPlugin, instrument: bool) -> Option<&FlPluginDbEntry> {
        // 1) identity
        for e in &self.list {
            if plugin.format == ForeignPluginFormat::Vst3
                && plugin.has_class_id
                && e.has_class_id
                && e.format == ForeignPluginFormat::Vst3
                && (e.class_id == plugin.class_id || com_order(&e.class_id) == plugin.class_id)
            {
                return Some(e);
            }
            if plugin.format == ForeignPluginFormat::Clap && !plugin.clap_id.is_empty() && e.clap_id == plugin.clap_id {
                return Some(e);
            }
            if plugin.format == ForeignPluginFormat::Vst2
                && plugin.vst2_id != 0
                && e.vst2_id == plugin.vst2_id
                && e.format == ForeignPluginFormat::Vst2
            {
                return Some(e);
            }
        }
        // 2) the file the project saved
        let saved = path_key(&plugin.path);
        if !saved.is_empty() {
            for e in &self.list {
                if path_key(&e.path) == saved {
                    return Some(e);
                }
            }
        }
        // 3) name, same role, preferring the same format
        let name_or_stem = if plugin.name.is_empty() { stem(&plugin.path) } else { plugin.name.clone() };
        let key = plugin_name_key(&name_or_stem);
        if key.is_empty() {
            return None;
        }
        let role = if instrument { 2 } else { 1 };
        let mut by_name = None;
        for e in &self.list {
            if e.role != 0 && e.role != role {
                continue;
            }
            if plugin_name_key(&e.name) != key && plugin_name_key(&stem(&e.path)) != key {
                continue;
            }
            if e.format == plugin.format {
                return Some(e);
            }
            if by_name.is_none() {
                by_name = Some(e);
            }
        }
        by_name
    }

    // Folders holding the database's plugins (for a .vst3 bundle, the folder that contains the bundle).
    pub fn plugin_folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = Vec::new();
        for e in &self.list {
            if e.path.is_empty() {
                continue;
            }
            let mut folder = parent_of(&e.path);
            let l = lower(&e.path);
            if let Some(bundle) = l.find(".vst3\\") {
                folder = parent_of(&e.path[..bundle + 5]);
            } else if let Some(bundle2) = l.find(".vst3/") {
                folder = parent_of(&e.path[..bundle2 + 5]);
            }
            if folder.is_empty() {
                continue;
            }
            if !folders.iter().any(|f| path_key(f) == path_key(&folder)) {
                folders.push(folder);
            }
        }
        folders
    }
}

pub fn plugin_file_matches(file: &str, plugin: &ForeignPlugin, entry: Option<&FlPluginDbEntry>) -> bool {
    let f = path_key(file);
    if f.is_empty() {
        return false;
    }
    if f == path_key(&plugin.path) || entry.is_some_and(|e| f == path_key(&e.path)) {
        return true;
    }
    let key = plugin_name_key(&stem(file));
    if key.is_empty() {
        return false;
    }
    // a Waves sub-plugin lives in whichever WaveShell version is installed
    let shell = |k: &str| k.starts_with("waveshell");
    if shell(&key) && (shell(&plugin_name_key(&plugin.name)) || shell(&plugin_name_key(&stem(&plugin.path)))) {
        return true;
    }
    key == plugin_name_key(&plugin.name)
        || key == plugin_name_key(&stem(&plugin.path))
        || entry.is_some_and(|e| key == plugin_name_key(&e.name) || key == plugin_name_key(&stem(&e.path)))
}

#[derive(Clone, Debug)]
pub struct FlpPluginUse {
    pub plugin: ForeignPlugin,
    pub instrument: bool,
}

pub fn flp_foreign_plugins(project: &Project) -> Vec<FlpPluginUse> {
    let wanted = |p: &ForeignPlugin| {
        matches!(p.format, ForeignPluginFormat::Vst2 | ForeignPluginFormat::Vst3 | ForeignPluginFormat::Clap)
    };
    let mut uses = Vec::new();
    for c in &project.channels {
        let mut p = ForeignPlugin::default();
        if c.plugin_name == "Fruity Wrapper" && crate::flwrapper::parse_fl_wrapper(&c.plugin_state, &mut p) && wanted(&p) {
            uses.push(FlpPluginUse { plugin: p, instrument: true });
        }
    }
    for insert in &project.mixer {
        for slot in &insert.slots {
            let mut p = ForeignPlugin::default();
            if slot.plugin == "Fruity Wrapper" && crate::flwrapper::parse_fl_wrapper(&slot.state, &mut p) && wanted(&p) {
                uses.push(FlpPluginUse { plugin: p, instrument: false });
            }
        }
    }
    uses
}

// A sample an .flp references, on this PC: the path with FL's variables resolved if it exists; otherwise the same
// file re-rooted from another machine's FL user data / FL install / user profile to this PC's, or next to the
// project (the project folder, then its sub-folders named in the original path). Empty when none exists.
pub fn locate_fl_sample(
    fl_path: &str,
    roots: &FlPathRoots,
    project_folder: &str,
    file_exists: impl Fn(&str) -> bool,
) -> String {
    if fl_path.is_empty() {
        return String::new();
    }
    let resolved = resolve_fl_path(fl_path, roots);
    if !resolved.is_empty() && file_exists(&resolved) {
        return resolved;
    }

    let mut path = if resolved.is_empty() { fl_path.to_string() } else { resolved };
    path = path.replace('/', "\\");
    let l = lower(&path);
    let mut candidates: Vec<String> = Vec::new();

    // another machine's FL user data folder or FL install
    if let Some(il) = l.find("\\image-line\\fl studio") {
        let after_marker = il + "\\image-line\\".len();
        if let Some(end) = l[after_marker..].find('\\').map(|i| i + after_marker) {
            let component = &l[after_marker..end];
            let rest = &path[end..];
            if component == "fl studio" && !roots.user_data.is_empty() {
                candidates.push(format!("{}{rest}", roots.user_data));
            } else if !roots.factory_data.is_empty() {
                candidates.push(format!("{}{rest}", roots.factory_data));
            }
        }
    }
    // another machine's FL Shared data folder: this PC's
    if let Some(il) = l.find("\\image-line\\") {
        if !roots.shared_data.is_empty() {
            let mut shared = roots.shared_data.clone();
            while shared.ends_with(['\\', '/']) {
                shared.pop();
            }
            candidates.push(format!("{}{}", shared, &path[il + "\\image-line".len()..]));
        }
    }
    // another user's profile: X:\Users\<name>\rest → this user's profile
    if !roots.home.is_empty() && l.len() > 9 && &l[1..9] == ":\\users\\" {
        if let Some(end) = l[9..].find('\\').map(|i| i + 9) {
            candidates.push(format!("{}{}", roots.home, &path[end..]));
        }
    }

    // next to the project: the file itself, then with its last folders
    if !project_folder.is_empty() {
        let mut base = project_folder.to_string();
        while base.ends_with(['\\', '/']) {
            base.pop();
        }
        let mut tail = String::new();
        let mut rest = path.clone();
        for _ in 0..4 {
            let slash = rest.rfind('\\');
            let part = match slash {
                Some(i) => rest[i + 1..].to_string(),
                None => rest.clone(),
            };
            if part.is_empty() || part.contains(':') {
                break;
            }
            tail = if tail.is_empty() { part.clone() } else { format!("{part}\\{tail}") };
            candidates.push(format!("{base}\\{tail}"));
            match slash {
                Some(i) => rest.truncate(i),
                None => break,
            }
        }
    }

    for c in candidates {
        if file_exists(&c) {
            return c;
        }
    }
    String::new()
}

// --- round 190sb: the database kept between starts ---

const CACHE_HEADER: &str = "LYNX FL plugin database cache 1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlPluginDbFileStamp {
    pub path: String,
    pub size: i64,
    pub modified: i64, // bytes, ms since 1970
}

#[derive(Clone, Debug, Default)]
pub struct FlPluginDbCache {
    files: BTreeMap<String, CachedFile>,
}

#[derive(Clone, Debug, Default)]
struct CachedFile {
    size: i64,
    modified: i64,
    entries: Vec<FlPluginDbEntry>,
}

// a field of a cache line: \ t n escaped, so a name with a tab or a line break stays one field
fn put_field(out: &mut String, s: &str) {
    out.push('\t');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
}

fn split_fields(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\t' {
            fields.push(String::new());
        } else if c == b'\\' && i + 1 < bytes.len() {
            i += 1;
            let n = bytes[i] as char;
            fields.last_mut().unwrap().push(match n {
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                _ => n,
            });
        } else {
            // keep UTF-8 sequences together
            let ch = line[i..].chars().next().unwrap();
            fields.last_mut().unwrap().push(ch);
            i += ch.len_utf8() - 1;
        }
        i += 1;
    }
    fields
}

fn to_int64(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    s.parse::<i64>().ok()
}

impl FlPluginDbCache {
    // the entries kept for this file, or None when it is new or its size / time changed
    pub fn find(&self, stamp: &FlPluginDbFileStamp) -> Option<&[FlPluginDbEntry]> {
        let f = self.files.get(&stamp.path)?;
        if f.size != stamp.size || f.modified != stamp.modified {
            return None;
        }
        Some(&f.entries)
    }

    pub fn put(&mut self, stamp: &FlPluginDbFileStamp, entries: Vec<FlPluginDbEntry>) {
        self.files.insert(stamp.path.clone(), CachedFile { size: stamp.size, modified: stamp.modified, entries });
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn serialise(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::from(CACHE_HEADER);
        out.push('\n');
        for (path, file) in &self.files {
            out.push('F');
            put_field(&mut out, path);
            put_field(&mut out, &file.size.to_string());
            put_field(&mut out, &file.modified.to_string());
            put_field(&mut out, &file.entries.len().to_string());
            out.push('\n');
            for e in &file.entries {
                let mut id = String::new();
                for &b in &e.class_id {
                    id.push(HEX[(b >> 4) as usize] as char);
                    id.push(HEX[(b & 15) as usize] as char);
                }
                out.push('E');
                put_field(&mut out, &e.name);
                put_field(&mut out, &e.vendor);
                put_field(&mut out, &e.path);
                put_field(&mut out, &e.source);
                put_field(&mut out, &(e.format as i32).to_string());
                put_field(&mut out, &e.role.to_string());
                put_field(&mut out, &id);
                put_field(&mut out, if e.has_class_id { "1" } else { "0" });
                put_field(&mut out, &e.clap_id);
                put_field(&mut out, &e.vst2_id.to_string());
                out.push('\n');
            }
        }
        out.push_str("end\n"); // (a file cut short is not a cache)
        out
    }

    pub fn parse(text: &str) -> FlPluginDbCache {
        let none = FlPluginDbCache::default();
        let mut cache = FlPluginDbCache::default();
        let mut pos = 0usize;
        let mut next_line = || -> Option<&str> {
            if pos >= text.len() {
                return None;
            }
            let end = text[pos..].find('\n').map(|i| i + pos);
            let line = match end {
                Some(e) => &text[pos..e],
                None => &text[pos..],
            };
            pos = match end {
                Some(e) => e + 1,
                None => text.len(),
            };
            Some(line)
        };
        let hex_value = |c: u8| -> i32 {
            match c {
                b'0'..=b'9' => (c - b'0') as i32,
                b'a'..=b'f' => (c - b'a' + 10) as i32,
                _ => -1,
            }
        };
        match next_line() {
            Some(line) if line == CACHE_HEADER => {}
            _ => return none,
        }
        while let Some(line) = next_line() {
            if line == "end" {
                return if pos == text.len() { cache } else { none };
            }
            let f = split_fields(line);
            if f.len() != 5 || f[0] != "F" {
                return none;
            }
            let (Some(size), Some(modified), Some(count)) = (to_int64(&f[2]), to_int64(&f[3]), to_int64(&f[4])) else {
                return none;
            };
            if !(0..=4096).contains(&count) {
                return none;
            }
            let mut file = CachedFile { size, modified, entries: Vec::new() };
            for _ in 0..count {
                let Some(line) = next_line() else { return none };
                let e = split_fields(line);
                if e.len() != 11 || e[0] != "E" {
                    return none;
                }
                let (Some(format), Some(role), Some(vst2)) = (to_int64(&e[5]), to_int64(&e[6]), to_int64(&e[10])) else {
                    return none;
                };
                let max_format = ForeignPluginFormat::Other as i32;
                if !(0..=max_format as i64).contains(&format)
                    || !(0..=u32::MAX as i64).contains(&vst2)
                    || e[7].len() != 32
                    || (e[8] != "0" && e[8] != "1")
                {
                    return none;
                }
                let mut entry = FlPluginDbEntry {
                    name: e[1].clone(),
                    vendor: e[2].clone(),
                    path: e[3].clone(),
                    source: e[4].clone(),
                    format: format_from_i32(format as i32),
                    role: role as i32,
                    ..Default::default()
                };
                let id = e[7].as_bytes();
                for b in 0..16 {
                    let hi = hex_value(id[2 * b]);
                    let lo = hex_value(id[2 * b + 1]);
                    if hi < 0 || lo < 0 {
                        return none;
                    }
                    entry.class_id[b] = (hi * 16 + lo) as u8;
                }
                entry.has_class_id = e[8] == "1";
                entry.clap_id = e[9].clone();
                entry.vst2_id = vst2 as u32;
                file.entries.push(entry);
            }
            cache.files.insert(f[1].clone(), file);
        }
        none // (no "end" line)
    }
}

fn format_from_i32(v: i32) -> ForeignPluginFormat {
    match v {
        1 => ForeignPluginFormat::Vst2,
        2 => ForeignPluginFormat::Vst3,
        3 => ForeignPluginFormat::Clap,
        4 => ForeignPluginFormat::Other,
        _ => ForeignPluginFormat::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_from_path() {
        assert_eq!(plugin_format_from_path("C:\\x\\A.VST3"), ForeignPluginFormat::Vst3);
        assert_eq!(plugin_format_from_path("C:\\x\\A.clap"), ForeignPluginFormat::Clap);
        assert_eq!(plugin_format_from_path("C:\\x\\A.dll"), ForeignPluginFormat::Vst2);
        assert_eq!(plugin_format_from_path("C:\\x\\A.txt"), ForeignPluginFormat::None);
    }

    #[test]
    fn name_key_strips_suffixes() {
        assert_eq!(plugin_name_key("Serum_x64"), "serum");
        assert_eq!(plugin_name_key("Vital.vst3"), "vital");
        assert_eq!(plugin_name_key("WaveShell1-VST3 15.5_ x64"), "waveshell1vst3155");
    }

    #[test]
    fn nfo_entries() {
        let text = "ps_name=Serum\nps_file_filename_1=C:\\Plugins\\Serum_x64.dll\nps_file_vendorname_1=Xfer\nps_file_type_1=2\nps_file_guid_1={01234567-89AB-CDEF-0123-456789ABCDEF}\n";
        let e = parse_fl_plugin_nfo(text, "C:\\db\\Generators\\Serum.nfo");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "Serum");
        assert_eq!(e[0].vendor, "Xfer");
        assert_eq!(e[0].format, ForeignPluginFormat::Vst2);
        assert_eq!(e[0].role, 2);
        assert!(e[0].has_class_id);
        assert_eq!(e[0].class_id[0], 0x01);
    }

    #[test]
    fn nfo_role_falls_back_to_folder() {
        let text = "ps_file_filename_1=C:\\Plugins\\A.dll\n";
        let e = parse_fl_plugin_nfo(text, "C:\\db\\Effects\\A.nfo");
        assert_eq!(e[0].role, 1);
    }

    #[test]
    fn db_add_fills_missing_fields() {
        let mut db = FlPluginDb::default();
        let mut a = FlPluginDbEntry { path: "C:\\P\\A.dll".into(), name: "A".into(), ..Default::default() };
        db.add(&a);
        a.vendor = "V".into();
        a.role = 1;
        db.add(&a);
        assert_eq!(db.entries().len(), 1);
        assert_eq!(db.entries()[0].vendor, "V");
        assert_eq!(db.entries()[0].role, 1);
    }

    #[test]
    fn match_by_identity_path_and_name() {
        let mut db = FlPluginDb::default();
        db.add(&FlPluginDbEntry {
            name: "Serum".into(),
            path: "C:\\P\\Serum.vst3".into(),
            format: ForeignPluginFormat::Vst3,
            class_id: {
                let mut c = [0u8; 16];
                c[0] = 1;
                c
            },
            has_class_id: true,
            role: 2,
            ..Default::default()
        });
        let mut p = ForeignPlugin::default();
        p.format = ForeignPluginFormat::Vst3;
        p.class_id[0] = 1;
        p.has_class_id = true;
        assert_eq!(db.match_plugin(&p, true).unwrap().name, "Serum");
        let mut p2 = ForeignPlugin::default();
        p2.format = ForeignPluginFormat::Vst3;
        p2.path = "C:/p/serum.VST3".into();
        assert_eq!(db.match_plugin(&p2, true).unwrap().name, "Serum");
        let mut p3 = ForeignPlugin::default();
        p3.name = "Serum_x64".into();
        assert_eq!(db.match_plugin(&p3, true).unwrap().name, "Serum");
    }

    #[test]
    fn plugin_folders_dedup_and_bundle() {
        let mut db = FlPluginDb::default();
        db.add(&FlPluginDbEntry { path: "C:\\VST\\A.dll".into(), ..Default::default() });
        db.add(&FlPluginDbEntry { path: "C:\\VST\\B.dll".into(), ..Default::default() });
        db.add(&FlPluginDbEntry { path: "C:\\VST3\\Foo.vst3\\Contents\\x86_64-win\\Foo.vst3".into(), ..Default::default() });
        assert_eq!(db.plugin_folders(), vec!["C:\\VST".to_string(), "C:\\VST3".to_string()]);
    }

    #[test]
    fn plugin_file_matches_rules() {
        let mut p = ForeignPlugin::default();
        p.name = "Serum".into();
        p.path = "C:\\P\\Serum.vst3".into();
        assert!(plugin_file_matches("C:\\P\\Serum.vst3", &p, None));
        assert!(plugin_file_matches("D:\\Other\\Serum_x64.dll", &p, None));
        assert!(!plugin_file_matches("D:\\Other\\Vital.dll", &p, None));
        let mut waves = ForeignPlugin::default();
        waves.name = "WaveShell1-VST3 15.5".into();
        assert!(plugin_file_matches("C:\\W\\WaveShell1-VST3 16.0.vst3", &waves, None));
    }

    #[test]
    fn locate_sample_reroots() {
        let roots = FlPathRoots { user_data: "C:\\Users\\me\\FL".into(), ..Default::default() };
        let exists = |p: &str| p == "C:\\Users\\me\\FL\\Packs\\a.wav";
        let got = locate_fl_sample("%FLStudioUserData%\\Packs\\a.wav", &roots, "", exists);
        assert_eq!(got, "C:\\Users\\me\\FL\\Packs\\a.wav");
        // another machine's Image-Line folder is re-rooted to this PC's user data
        let got = locate_fl_sample("D:\\Image-Line\\FL Studio\\Packs\\a.wav", &roots, "", exists);
        assert_eq!(got, "C:\\Users\\me\\FL\\Packs\\a.wav");
    }

    #[test]
    fn locate_sample_next_to_project() {
        let roots = FlPathRoots::default();
        let exists = |p: &str| p == "C:\\Proj\\Samples\\kick.wav";
        let got = locate_fl_sample("D:\\Old\\Samples\\kick.wav", &roots, "C:\\Proj", exists);
        assert_eq!(got, "C:\\Proj\\Samples\\kick.wav");
    }

    #[test]
    fn cache_roundtrip() {
        let mut cache = FlPluginDbCache::default();
        cache.put(
            &FlPluginDbFileStamp { path: "C:\\db\\A.nfo".into(), size: 12, modified: 34 },
            vec![FlPluginDbEntry {
                name: "A\tb".into(),
                vendor: "V".into(),
                path: "C:\\P\\A.dll".into(),
                source: "src".into(),
                format: ForeignPluginFormat::Vst2,
                role: 1,
                class_id: [1; 16],
                has_class_id: true,
                clap_id: "clap".into(),
                vst2_id: 99,
            }],
        );
        let text = cache.serialise();
        let back = FlPluginDbCache::parse(&text);
        assert_eq!(back.len(), 1);
        let entries = back.find(&FlPluginDbFileStamp { path: "C:\\db\\A.nfo".into(), size: 12, modified: 34 }).unwrap();
        assert_eq!(entries[0].name, "A\tb");
        assert_eq!(entries[0].vst2_id, 99);
        assert!(back.find(&FlPluginDbFileStamp { path: "C:\\db\\A.nfo".into(), size: 13, modified: 34 }).is_none());
    }

    #[test]
    fn cache_parse_rejects_truncated() {
        assert_eq!(FlPluginDbCache::parse("").len(), 0);
        assert_eq!(FlPluginDbCache::parse("LYNX FL plugin database cache 1\nF\tx").len(), 0);
        assert_eq!(FlPluginDbCache::parse("LYNX FL plugin database cache 1\nend\nx").len(), 0);
    }
}

//! Port of `src/core/ProjectSafety.h` / `.cpp`: backup names and rotation, "save new version",
//! crash recovery, sample packages and the Versions panel's naming and labels.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::preferences::is_backup_of as prefs_is_backup_of;
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupKind {
    Autosaved,
    Overwritten,
}

fn kind_word(kind: BackupKind) -> &'static str {
    if kind == BackupKind::Overwritten { "overwritten" } else { "autosaved" }
}

/// "_<digits>" at the end: where it starts, or None.
fn version_suffix(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = s.len();
    while i > 0 && b[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == s.len() || i < 2 || b[i - 1] != b'_' {
        return None;
    }
    Some(i - 1)
}

/// " (autosaved on dddd-dd-dd at ddhdd)" / " (overwritten on ...)", optionally followed by "_N".
fn is_new_stamp(rest: &str) -> bool {
    let body = match version_suffix(rest) {
        Some(v) => &rest[..v],
        None => rest,
    };
    for kind in [BackupKind::Autosaved, BackupKind::Overwritten] {
        let head = format!(" ({} on ", kind_word(kind));
        let pattern = b"dddd-dd-dd at ddhdd)";
        if body.len() != head.len() + pattern.len() || !body.starts_with(&head) {
            continue;
        }
        let tail = body.as_bytes();
        let mut ok = true;
        for (i, p) in pattern.iter().enumerate() {
            let c = tail[head.len() + i];
            ok = if *p == b'd' { c.is_ascii_digit() } else { c == *p };
            if !ok {
                break;
            }
        }
        if ok {
            return true;
        }
    }
    false
}

pub fn backup_name(stem: &str, kind: BackupKind, year: i32, month: i32, day: i32, hour: i32, minute: i32) -> String {
    format!("{stem} ({} on {year:04}-{month:02}-{day:02} at {hour:02}h{minute:02})", kind_word(kind))
}

/// True when `name` (no extension) is a backup of project `stem`.
pub fn is_backup_of(name: &str, stem: &str) -> bool {
    if prefs_is_backup_of(name, stem) {
        return true;
    }
    name.len() > stem.len() && name.starts_with(stem) && is_new_stamp(&name[stem.len()..])
}

pub fn backup_kind(name: &str) -> BackupKind {
    if name.contains(" (overwritten on ") { BackupKind::Overwritten } else { BackupKind::Autosaved }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupFile {
    pub name: String,
    pub time: i64,
}

fn backups_of(files: &[BackupFile], stem: &str) -> Vec<BackupFile> {
    let mut mine: Vec<BackupFile> = files.iter().filter(|f| is_backup_of(&f.name, stem)).cloned().collect();
    mine.sort_by(|a, b| if a.time != b.time { a.time.cmp(&b.time) } else { a.name.cmp(&b.name) });
    mine
}

/// The backups of `stem` that go when only the `keep` newest are kept (oldest first).
pub fn backups_to_remove(files: &[BackupFile], stem: &str, keep: i32) -> Vec<String> {
    let mine = backups_of(files, stem);
    let k = keep.max(1) as usize;
    if mine.len() <= k {
        return Vec::new();
    }
    mine[..mine.len() - k].iter().map(|f| f.name.clone()).collect()
}

/// The newest backup of `stem` ("" if none).
pub fn newest_backup(files: &[BackupFile], stem: &str, include_overwritten: bool) -> String {
    backups_of(files, stem)
        .iter()
        .rev()
        .find(|f| include_overwritten || backup_kind(&f.name) != BackupKind::Overwritten)
        .map(|f| f.name.clone())
        .unwrap_or_default()
}

/// The file to offer after LYNX did not close properly.
pub fn crash_recovery_candidate(files: &[BackupFile], session_start: i64) -> String {
    let mut best: Option<&BackupFile> = None;
    for f in files {
        if f.time >= session_start
            && backup_kind(&f.name) != BackupKind::Overwritten
            && !is_temporary_save_name(&f.name)
            && best.is_none_or(|b| f.time > b.time || (f.time == b.time && f.name > b.name))
        {
            best = Some(f);
        }
    }
    best.map(|f| f.name.clone()).unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionMarker {
    pub start_ms: i64,
    pub pid: u32,
    pub process_start: u64,
    pub legacy: bool,
}

pub fn session_marker_text(start_ms: i64, pid: u32, process_start: u64) -> String {
    format!("start={start_ms}\npid={pid}\nprocessStart={process_start}\n")
}

// std::stoll: skip whitespace, optional sign, digits; stops at the first non-digit
// ("12-34" is 12). Overflow throws -> None.
fn leading_i64(text: &str) -> Option<i64> {
    let t = text.trim_start_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'));
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    t[..i].parse::<i64>().ok()
}

// std::stoull / std::stoul: same, but a leading '-' wraps modulo 2^64 ("-1" is u64::MAX);
// a magnitude past u64 throws -> None.
fn leading_u64(text: &str) -> Option<u64> {
    let t = text.trim_start_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'));
    let b = t.as_bytes();
    let mut i = 0;
    let neg = i < b.len() && b[i] == b'-';
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let start = i;
    let mut v: u64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.checked_mul(10)?.checked_add((b[i] - b'0') as u64)?;
        i += 1;
    }
    if i == start {
        return None;
    }
    Some(if neg { v.wrapping_neg() } else { v })
}

pub fn parse_session_marker(text: &str, out: &mut SessionMarker) -> bool {
    *out = SessionMarker::default();
    let value = |key: &str| -> Option<&str> {
        let at = text.find(key)?;
        let from = at + key.len();
        let end = text[from..].find('\n').map(|p| from + p).unwrap_or(text.len());
        Some(&text[from..end])
    };
    if !text.contains("start=") {
        // an older LYNX's marker: the start time alone
        let Some(first) = text.find(|c: char| c.is_ascii_digit()) else {
            return false;
        };
        let Some(n) = leading_i64(&text[first..]) else {
            return false;
        };
        out.start_ms = n;
        out.legacy = true;
        return true;
    }
    let Some(start) = value("start=").and_then(leading_i64) else {
        return false;
    };
    let Some(pid) = value("pid=").and_then(leading_u64) else {
        return false;
    };
    out.start_ms = start;
    out.pid = pid as u32;
    // C++: a missing or empty processStart is 0, but a present unparsable one throws (false,
    // with startMs/pid already written into out).
    if let Some(v) = value("processStart=") {
        if !v.is_empty() {
            let Some(ps) = leading_u64(v) else { return false };
            out.process_start = ps;
        }
    }
    true
}

/// The newest start among the markers whose process is not running; -1 when none ended.
pub fn newest_ended_session(markers: &[SessionMarker], running: Option<&dyn Fn(u32, u64) -> bool>) -> i64 {
    let mut newest = -1;
    for m in markers {
        let is_running = running.map(|r| r(m.pid, m.process_start)).unwrap_or(false);
        if m.legacy || !is_running {
            newest = newest.max(m.start_ms);
        }
    }
    newest
}

/// True for a save's temporary file: "<name>_temp" + 1-8 hex digits.
pub fn is_temporary_save_name(name: &str) -> bool {
    let Some(at) = name.rfind("_temp") else {
        return false;
    };
    let digits = &name[at + 5..];
    !digits.is_empty() && digits.len() <= 8 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `stem` if free, else stem + "_2", "_3"...
pub fn unique_name(stem: &str, taken: Option<&dyn Fn(&str) -> bool>) -> String {
    if taken.is_none_or(|t| !t(stem)) {
        return stem.to_string();
    }
    let mut n = 2;
    loop {
        let name = format!("{stem}_{n}");
        if taken.is_none_or(|t| !t(&name)) {
            return name;
        }
        n += 1;
    }
}

/// "Save new version": "Song" -> "Song_2", "Song_2" -> "Song_3"...
pub fn next_version_name(stem: &str, taken: Option<&dyn Fn(&str) -> bool>) -> String {
    let mut base = stem;
    let mut n: i64 = 1;
    if let Some(v) = version_suffix(stem) {
        if stem.len() - v <= 10 {
            n = stem[v + 1..].parse().unwrap_or(1);
            base = &stem[..v];
        }
    }
    loop {
        n += 1;
        let name = format!("{base}_{n}");
        if taken.is_none_or(|t| !t(&name)) {
            return name;
        }
    }
}

pub mod versions {
    use super::*;

    pub fn family_of(stem: &str, mut number: Option<&mut i32>) -> String {
        if let Some(n) = number.as_deref_mut() {
            *n = 1;
        }
        let Some(v) = version_suffix(stem) else {
            return stem.to_string();
        };
        if stem.len() - v > 10 {
            return stem.to_string();
        }
        if let Some(n) = number.as_deref_mut() {
            *n = stem[v + 1..].parse::<i64>().unwrap_or(1).min(2_000_000_000) as i32;
        }
        stem[..v].to_string()
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct FileInfo {
        pub name: String,
        pub time: i64,
        pub size: i64,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Kind {
        #[default]
        Version,
        Autosaved,
        Overwritten,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Entry {
        pub name: String,
        pub kind: Kind,
        pub number: i32,
        pub time: i64,
        pub size: i64,
        pub current: bool,
        pub label: String,
    }

    pub type Labels = BTreeMap<String, String>;

    pub fn list(
        project_folder: &[FileInfo],
        backup_folder: &[FileInfo],
        current_stem: &str,
        current_is_saved: bool,
        version_labels: &Labels,
        backup_labels: &Labels,
    ) -> Vec<Entry> {
        let mut out = Vec::new();
        let family = family_of(current_stem, None);
        let label_of = |labels: &Labels, name: &str| labels.get(name).cloned().unwrap_or_default();
        let mut members: BTreeSet<String> = BTreeSet::new();
        members.insert(current_stem.to_string());
        if current_is_saved {
            for f in project_folder {
                let mut number = 1;
                if family_of(&f.name, Some(&mut number)) != family {
                    continue;
                }
                members.insert(f.name.clone());
                out.push(Entry {
                    name: f.name.clone(),
                    kind: Kind::Version,
                    number,
                    time: f.time,
                    size: f.size,
                    current: f.name == current_stem,
                    label: label_of(version_labels, &f.name),
                });
            }
        }
        for f in backup_folder {
            if members.iter().any(|m| is_backup_of(&f.name, m)) {
                out.push(Entry {
                    name: f.name.clone(),
                    kind: if backup_kind(&f.name) == BackupKind::Overwritten { Kind::Overwritten } else { Kind::Autosaved },
                    number: 0,
                    time: f.time,
                    size: f.size,
                    current: false,
                    label: label_of(backup_labels, &f.name),
                });
            }
        }
        out.sort_by(|a, b| {
            if a.time != b.time {
                return b.time.cmp(&a.time);
            }
            if a.kind != b.kind {
                return a.kind.cmp(&b.kind);
            }
            b.name.cmp(&a.name)
        });
        out
    }

    pub fn labels_file_name(family: &str) -> String {
        format!("{family}.version-labels.txt")
    }

    pub fn clean_label(text: &str) -> String {
        let mut s: String = text
            .chars()
            .map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c })
            .collect();
        s = s.trim_matches(' ').to_string();
        if s.len() > 80 {
            let mut cut = 80;
            while cut > 0 && !s.is_char_boundary(cut) {
                cut -= 1;
            }
            s.truncate(cut);
        }
        s
    }

    pub fn labels_to_text(labels: &Labels) -> String {
        let mut text = String::new();
        for (name, label) in labels {
            let clean = clean_label(label);
            if !clean.is_empty() && !name.is_empty() && !name.contains(['\t', '\n', '\r']) {
                text.push_str(name);
                text.push('\t');
                text.push_str(&clean);
                text.push('\n');
            }
        }
        text
    }

    pub fn labels_from_text(text: &str) -> Labels {
        let mut labels = Labels::new();
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some((name, label)) = line.split_once('\t') else { continue };
            if name.is_empty() {
                continue;
            }
            let label = clean_label(label);
            if !label.is_empty() {
                labels.insert(name.to_string(), label);
            }
        }
        labels
    }

    pub fn pruned(labels: &Labels, exists: Option<&dyn Fn(&str) -> bool>) -> Labels {
        labels
            .iter()
            .filter(|(name, _)| exists.is_none_or(|e| e(name)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn without_labelled(files: &[BackupFile], labels: &Labels) -> Vec<BackupFile> {
        files
            .iter()
            .filter(|f| labels.get(&f.name).is_none_or(|l| clean_label(l).is_empty()))
            .cloned()
            .collect()
    }

    pub fn copy_name(entry: &Entry, current_stem: &str) -> String {
        let mut base = entry.name.clone();
        if entry.kind != Kind::Version {
            if let Some(at) = base.rfind(" (") {
                let rest = &base[at + 2..];
                let stamped = at > 0
                    && (rest.starts_with("autosaved on ")
                        || rest.starts_with("overwritten on ")
                        || rest.as_bytes().first().is_some_and(|b| b.is_ascii_digit()));
                if stamped {
                    base.truncate(at);
                }
            }
        }
        if base.is_empty() {
            base = current_stem.to_string();
        }
        format!("{base} (copy)")
    }

    pub fn ago_value(seconds: i64, unit: &mut i32) -> i32 {
        let s = seconds.max(0);
        if s < 3600 {
            *unit = 0;
            (s / 60) as i32
        } else if s < 2 * 86400 {
            *unit = 1;
            (s / 3600) as i32
        } else {
            *unit = 2;
            (s / 86400).min(100000) as i32
        }
    }
}

pub fn is_relative_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let b = path.as_bytes();
    if b[0] == b'/' || b[0] == b'\\' {
        return false;
    }
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return false;
    }
    if path.contains("://") {
        return false;
    }
    true
}

pub fn join_path(folder: &str, relative: &str) -> String {
    if folder.is_empty() {
        return relative.to_string();
    }
    let sep = if folder.contains('\\') && !folder.contains('/') { '\\' } else { '/' };
    let rel: String = relative.chars().map(|c| if c == '/' || c == '\\' { sep } else { c }).collect();
    let rel = rel.trim_start_matches(sep);
    if folder.ends_with('/') || folder.ends_with('\\') {
        format!("{folder}{rel}")
    } else {
        format!("{folder}{sep}{rel}")
    }
}

/// FL's name for a recorded take.
pub fn recording_name(
    project_stem: &str,
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    insert_name: &str,
) -> String {
    let stem = if project_stem.is_empty() { "untitled" } else { project_stem };
    let mut name = format!("{stem}_{year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}");
    if !insert_name.is_empty() {
        name.push('_');
        name.push_str(insert_name);
    }
    name
}

pub const RECORDED_SUBFOLDER: &str = "Audio/Recorded";

/// Paths compared the way the file system would (separators unified; case folded).
pub fn same_path(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).all(|(x, y)| {
        let x = if x == b'\\' { b'/' } else { x };
        let y = if y == b'\\' { b'/' } else { y };
        x.eq_ignore_ascii_case(&y)
    })
}

pub fn unused_recordings(recorded: &[String], referenced: &[String]) -> Vec<String> {
    let mut unused: Vec<String> = Vec::new();
    for file in recorded {
        if file.is_empty()
            || referenced.iter().any(|o| same_path(file, o))
            || unused.iter().any(|o| same_path(file, o))
        {
            continue;
        }
        unused.push(file.clone());
    }
    unused
}

fn path_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn plays_sample_file(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Granulizer
            | InstrumentKind::Wavetraveller
            | InstrumentKind::Fruityslicer
            | InstrumentKind::Slicex
    )
}

/// Every user sample file `song` references, once each, in project order.
pub fn referenced_samples(song: &Song) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut add = |path: &str| {
        if !path.is_empty() && !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
    };
    for ch in song.channels.iter() {
        if !plays_sample_file(ch.instrument) {
            continue;
        }
        if ch.zones.is_empty() {
            add(&ch.sample_path);
        } else {
            for z in &ch.zones {
                add(&z.path);
            }
        }
    }
    for track in song.mixer.iter() {
        for slot in track.effects.iter() {
            add(&slot.sample_path);
        }
    }
    paths
}

/// Points the song's samples to their place in a package.
pub fn package_plan(song: &Song, subfolder: &str) -> BTreeMap<String, String> {
    let mut plan = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for path in referenced_samples(song) {
        let file = path_file_name(&path);
        if file.is_empty() {
            continue;
        }
        let dot = file.rfind('.');
        let (stem, ext) = match dot {
            Some(d) if d > 0 => (&file[..d], &file[d..]),
            _ => (file, ""),
        };
        let taken = |s: &str| used.contains(&format!("{s}{ext}").to_ascii_lowercase());
        let name = unique_name(stem, Some(&taken)) + ext;
        used.insert(name.to_ascii_lowercase());
        plan.insert(path, if subfolder.is_empty() { name } else { format!("{subfolder}/{name}") });
    }
    plan
}

/// Applies `moves` to every sample reference; returns how many references changed.
pub fn apply_relocations(song: &mut Song, moves: &BTreeMap<String, String>) -> i32 {
    let mut changed = 0;
    let mut relocate = |path: &mut String| {
        if let Some(to) = moves.get(path) {
            if to != path {
                *path = to.clone();
                changed += 1;
            }
        }
    };
    for ch in song.channels.edit() {
        relocate(&mut ch.sample_path);
        for z in &mut ch.zones {
            relocate(&mut z.path);
        }
    }
    for track in song.mixer.edit() {
        for slot in track.effects.edit() {
            relocate(&mut slot.sample_path);
        }
    }
    changed
}

/// After loading a project from `project_folder`: relative sample paths become paths inside it,
/// and missing samples are looked for next to the project by file name.
pub fn resolve_project_samples(
    song: &mut Song,
    project_folder: &str,
    file_exists: Option<&dyn Fn(&str) -> bool>,
) -> i32 {
    let Some(exists) = file_exists else { return 0 };
    if project_folder.is_empty() {
        return 0;
    }
    let mut moves: BTreeMap<String, String> = BTreeMap::new();
    for path in referenced_samples(song) {
        if is_relative_path(&path) {
            moves.insert(path.clone(), join_path(project_folder, &path));
            continue;
        }
        if exists(&path) {
            continue;
        }
        let file = path_file_name(&path);
        if file.is_empty() {
            continue;
        }
        for sub in ["", "samples", "Samples", "Audio", "Audio/Recorded"] {
            let folder = if sub.is_empty() { project_folder.to_string() } else { join_path(project_folder, sub) };
            let candidate = join_path(&folder, file);
            if exists(&candidate) {
                moves.insert(path.clone(), candidate);
                break;
            }
        }
    }
    if moves.is_empty() { 0 } else { apply_relocations(song, &moves) }
}

/// Compares two LYNX version strings; < 0: a older, 0: same, > 0: a newer.
pub fn compare_versions(a: &str, b: &str) -> i32 {
    fn numbers(v: &str) -> Vec<i64> {
        let mut parts = Vec::new();
        let mut n: i64 = 0;
        let mut in_number = false;
        for c in v.chars() {
            if c.is_ascii_digit() {
                n = (n * 10 + c.to_digit(10).unwrap() as i64).min(1_000_000_000);
                in_number = true;
            } else if c == '.' && in_number {
                parts.push(n);
                n = 0;
                in_number = false;
            } else {
                break;
            }
        }
        if in_number {
            parts.push(n);
        }
        parts
    }
    let x = numbers(a);
    let y = numbers(b);
    for i in 0..x.len().max(y.len()) {
        let p = x.get(i).copied().unwrap_or(0);
        let q = y.get(i).copied().unwrap_or(0);
        if p != q {
            return if p < q { -1 } else { 1 };
        }
    }
    0
}

pub fn saved_by_newer_version(saved_by: &str, running: &str) -> bool {
    !saved_by.is_empty() && compare_versions(saved_by, running) > 0
}

pub fn with_project_extension(name: &str, extension: &str) -> String {
    if name.to_ascii_lowercase().ends_with(&extension.to_ascii_lowercase()) {
        return name.to_string();
    }
    format!("{name}{extension}")
}

pub fn is_file_argument(argument: &str) -> bool {
    !argument.is_empty() && !argument.starts_with('-') && !is_desktop_field_code(argument)
}

/// A desktop-entry field code the launcher left in place.
pub fn is_desktop_field_code(argument: &str) -> bool {
    let b = argument.as_bytes();
    b.len() == 2 && b[0] == b'%' && b"fFuUickdDnNvm".contains(&b[1])
}

pub fn file_argument_path(argument: &str, exists: Option<&dyn Fn(&str) -> bool>) -> String {
    if !argument.contains("%%") || exists.is_some_and(|e| e(argument)) {
        return argument.to_string();
    }
    let b = argument.as_bytes();
    let mut unescaped: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        unescaped.push(b[i]);
        if b[i] == b'%' && i + 1 < b.len() && b[i + 1] == b'%' {
            i += 1;
        }
        i += 1;
    }
    let unescaped = String::from_utf8(unescaped).expect("unescaping keeps UTF-8");
    if exists.is_some_and(|e| e(&unescaped)) { unescaped } else { argument.to_string() }
}

pub fn startup_file_argument(arguments: &[String]) -> i32 {
    let mut i = 0;
    while i < arguments.len() && is_desktop_field_code(&arguments[i]) {
        i += 1;
    }
    if i < arguments.len() && is_file_argument(&arguments[i]) { i as i32 } else { -1 }
}

pub fn files_in_command_line(command_line: &str) -> Vec<String> {
    let mut files = Vec::new();
    let mut token: Vec<u8> = Vec::new();
    let mut quoted = false;
    let mut in_token = false;
    let mut finish = |token: &mut Vec<u8>, in_token: &mut bool| {
        if *in_token {
            let text = String::from_utf8(std::mem::take(token)).expect("a command line is UTF-8");
            if is_file_argument(&text) {
                files.push(text);
            }
        } else {
            token.clear();
        }
        *in_token = false;
    };
    let b = command_line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\\' && i + 1 < b.len() && b[i + 1] == b'"' {
            token.push(b'"');
            in_token = true;
            i += 1;
        } else if c == b'"' {
            quoted = !quoted;
            in_token = true;
        } else if c == b' ' && !quoted {
            finish(&mut token, &mut in_token);
        } else {
            token.push(c);
            in_token = true;
        }
        i += 1;
    }
    finish(&mut token, &mut in_token);
    files
}

#[cfg(test)]
mod tests {
    use super::versions::{ago_value, copy_name, family_of, labels_from_text, labels_to_text, Entry, Kind};
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::song::Song;

    // Port of tests/SafetyTests118.inc.
    #[test]
    fn safety_backup_names_like_fl() {
        let a = backup_name("Night Drive", BackupKind::Autosaved, 2026, 10, 20, 14, 9);
        assert_eq!(a, "Night Drive (autosaved on 2026-10-20 at 14h09)");
        let o = backup_name("Night Drive", BackupKind::Overwritten, 2026, 1, 2, 3, 4);
        assert_eq!(o, "Night Drive (overwritten on 2026-01-02 at 03h04)");
        assert!(is_backup_of(&a, "Night Drive") && is_backup_of(&o, "Night Drive"));
        assert!(is_backup_of(&(a.clone() + "_3"), "Night Drive"));
        assert!(is_backup_of("Night Drive (2026-10-16 09.05.03)", "Night Drive"));
        assert!(is_backup_of("Night Drive", "Night Drive"));
        assert!(!is_backup_of("Night Drive 2 (autosaved on 2026-10-20 at 14h09)", "Night Drive"));
        assert!(!is_backup_of("Night Drive (autosaved on 2026-10-20 at 14h0x)", "Night Drive"));
        assert!(!is_backup_of("Night Drive (saved on 2026-10-20 at 14h09)", "Night Drive"));
        assert_eq!(backup_kind(&o), BackupKind::Overwritten);
        assert_eq!(backup_kind(&a), BackupKind::Autosaved);
        assert_eq!(backup_kind("Song (2026-10-16 09.05.03)"), BackupKind::Autosaved);
    }

    #[test]
    fn safety_backup_rotation_by_time() {
        let files = vec![
            BackupFile { name: "Song (autosaved on 2026-10-20 at 10h00)".into(), time: 100 },
            BackupFile { name: "Song (overwritten on 2026-10-20 at 09h00)".into(), time: 50 },
            BackupFile { name: "Song (2026-10-19 23.00.00)".into(), time: 10 },
            BackupFile { name: "Song".into(), time: 5 },
            BackupFile { name: "Other (autosaved on 2026-10-20 at 11h00)".into(), time: 200 },
            BackupFile { name: "Song (autosaved on 2026-10-20 at 10h00)_2".into(), time: 150 },
        ];
        let gone = backups_to_remove(&files, "Song", 2);
        assert_eq!(gone.len(), 3);
        assert_eq!(gone, vec!["Song", "Song (2026-10-19 23.00.00)", "Song (overwritten on 2026-10-20 at 09h00)"]);
        assert!(backups_to_remove(&files, "Song", 10).is_empty());
        assert!(backups_to_remove(&files, "Other", 1).is_empty());
        assert_eq!(newest_backup(&files, "Song", true), "Song (autosaved on 2026-10-20 at 10h00)_2");
        assert_eq!(newest_backup(&files, "Nope", true), "");

        let ow = vec![
            BackupFile { name: "A (overwritten on 2026-10-20 at 09h00)".into(), time: 90 },
            BackupFile { name: "A (autosaved on 2026-10-20 at 08h00)".into(), time: 80 },
        ];
        assert_eq!(newest_backup(&ow, "A", true), "A (overwritten on 2026-10-20 at 09h00)");
        assert_eq!(newest_backup(&ow, "A", false), "A (autosaved on 2026-10-20 at 08h00)");
    }

    #[test]
    fn safety_crash_recovery_candidate() {
        let files = vec![
            BackupFile { name: "Beat (autosaved on 2026-10-20 at 10h00)".into(), time: 100 },
            BackupFile { name: "recovered 2026-10-20 10-05-00".into(), time: 105 },
            BackupFile { name: "Beat (overwritten on 2026-10-20 at 10h06)".into(), time: 106 },
            BackupFile { name: "Old (autosaved on 2026-10-19 at 10h00)".into(), time: 10 },
        ];
        assert_eq!(crash_recovery_candidate(&files, 50), "recovered 2026-10-20 10-05-00");
        assert_eq!(crash_recovery_candidate(&files, 101), "recovered 2026-10-20 10-05-00");
        assert_eq!(crash_recovery_candidate(&files, 200), "");
    }

    #[test]
    fn safety_unique_and_version_names() {
        let taken: BTreeSet<&str> = ["Song", "Song_2", "Beat_7", "Beat_8"].into_iter().collect();
        let is_taken = |s: &str| taken.contains(s);
        assert_eq!(unique_name("Free", Some(&is_taken)), "Free");
        assert_eq!(unique_name("Song", Some(&is_taken)), "Song_3");
        assert_eq!(next_version_name("Song", Some(&is_taken)), "Song_3");
        assert_eq!(next_version_name("Song_2", Some(&is_taken)), "Song_3");
        assert_eq!(next_version_name("Beat_7", Some(&is_taken)), "Beat_9");
        assert_eq!(next_version_name("Mix", None), "Mix_2");
        assert_eq!(next_version_name("Mix_v2", None), "Mix_v2_2");
        assert_eq!(next_version_name("_5", None), "_5_2");
    }

    #[test]
    fn safety_paths_and_package_plan() {
        assert!(is_relative_path("samples/kick.wav"));
        assert!(!is_relative_path("C:\\x\\kick.wav"));
        assert!(!is_relative_path("/home/a.wav"));
        assert!(!is_relative_path("\\\\server\\a.wav"));
        assert!(!is_relative_path(""));
        assert_eq!(join_path("C:\\Projects\\Beat", "samples/kick.wav"), "C:\\Projects\\Beat\\samples\\kick.wav");
        assert_eq!(join_path("/home/u/Beat/", "samples/kick.wav"), "/home/u/Beat/samples/kick.wav");

        let mut song = Song::default();
        let mut add = |kind: InstrumentKind, path: &str| {
            song.channels.push(ChannelDef { instrument: kind, sample_path: path.into(), ..Default::default() });
        };
        add(InstrumentKind::Sampler, "D:\\Drums\\Kick.wav");
        add(InstrumentKind::Sampler, "E:\\Other\\kick.wav");
        add(InstrumentKind::AudioClip, "D:\\Vox\\lead.flac");
        add(InstrumentKind::Sampler, "D:\\Drums\\Kick.wav");
        add(InstrumentKind::Synth, "D:\\ignored.wav");
        assert_eq!(referenced_samples(&song).len(), 3);

        let plan = package_plan(&song, "samples");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan["D:\\Drums\\Kick.wav"], "samples/Kick.wav");
        assert_eq!(plan["E:\\Other\\kick.wav"], "samples/kick_2.wav");
        assert_eq!(plan["D:\\Vox\\lead.flac"], "samples/lead.flac");

        apply_relocations(&mut song, &plan);
        song.channels.edit()[2].sample_path = "C:\\Old place\\lead.flac".into();
        let disk = ["/x/Beat/samples/Kick.wav", "/x/Beat/Audio/lead.flac"];
        let exists = |p: &str| disk.contains(&p);
        let changed = resolve_project_samples(&mut song, "/x/Beat", Some(&exists));
        assert_eq!(changed, 4);
        assert_eq!(song.channels[0].sample_path, "/x/Beat/samples/Kick.wav");
        assert_eq!(song.channels[3].sample_path, "/x/Beat/samples/Kick.wav");
        assert_eq!(song.channels[1].sample_path, "/x/Beat/samples/kick_2.wav");
        assert_eq!(song.channels[2].sample_path, "/x/Beat/Audio/lead.flac");
        assert_eq!(resolve_project_samples(&mut song, "/x/Beat", Some(&exists)), 0);
    }

    #[test]
    fn safety_project_extension_and_open_requests() {
        assert_eq!(with_project_extension("beat", ".lynx"), "beat.lynx");
        assert_eq!(with_project_extension("beat.v2", ".lynx"), "beat.v2.lynx");
        assert_eq!(with_project_extension("beat.lynx", ".lynx"), "beat.lynx");
        assert_eq!(with_project_extension("BEAT.LYNX", ".lynx"), "BEAT.LYNX");
        assert_eq!(with_project_extension("lynx", ".lynx"), "lynx.lynx");
        // a non-ASCII name: the extension check must not slice inside a UTF-8 character
        assert_eq!(with_project_extension("/tmp/日本語", ".lynx"), "/tmp/日本語.lynx");
        assert_eq!(with_project_extension("/tmp/日本語.LYNX", ".lynx"), "/tmp/日本語.LYNX");

        assert!(is_file_argument("beat.lynx") && is_file_argument("/x/beat.lynx") && is_file_argument("C:\\x\\beat.lynx"));
        assert!(!is_file_argument("") && !is_file_argument("--lang") && !is_file_argument("-psn_0_123"));

        assert!(files_in_command_line("").is_empty());
        assert_eq!(files_in_command_line("/x/beat.lynx"), vec!["/x/beat.lynx"]);
        assert_eq!(files_in_command_line("\"/My Beats/a b.lynx\""), vec!["/My Beats/a b.lynx"]);
        assert_eq!(files_in_command_line("\"/a b/c.lynx\" /d.lynx"), vec!["/a b/c.lynx", "/d.lynx"]);
        assert_eq!(files_in_command_line("/say\\\"hi\\\".lynx"), vec!["/say\"hi\".lynx"]);
        assert_eq!(files_in_command_line("-psn_0_123 /x/música.lynx"), vec!["/x/música.lynx"]);
    }

    #[test]
    fn safety_desktop_field_codes_190sq() {
        for code in ["%f", "%F", "%u", "%U", "%i", "%c", "%k", "%d", "%D", "%n", "%N", "%v", "%m"] {
            assert!(is_desktop_field_code(code) && !is_file_argument(code));
        }
        for name in ["%%", "%x", "%", "%FF", "a%F", "%F.lynx", "100%.lynx", "beat.lynx"] {
            assert!(!is_desktop_field_code(name));
        }
        assert!(is_file_argument("%F.lynx") && is_file_argument("100%.lynx") && is_file_argument("%%"));

        assert_eq!(startup_file_argument(&[]), -1);
        assert_eq!(startup_file_argument(&["%F".into()]), -1);
        assert_eq!(startup_file_argument(&["%U".into(), "%i".into(), "/x/beat.lynx".into()]), 2);
        assert_eq!(startup_file_argument(&["beat.lynx".into(), "%F".into()]), 0);
        assert_eq!(startup_file_argument(&["--lang".into(), "de".into()]), -1);
        assert_eq!(startup_file_argument(&["%F".into(), "--lang".into(), "de".into()]), -1);

        assert!(files_in_command_line("%F").is_empty());
        assert_eq!(files_in_command_line("%U /x/a.lynx %i"), vec!["/x/a.lynx"]);

        let disk = ["/x/100% beat.lynx", "/y/a%%b.lynx"];
        let exists = |p: &str| disk.contains(&p);
        assert_eq!(file_argument_path("/x/100%% beat.lynx", Some(&exists)), "/x/100% beat.lynx");
        assert_eq!(file_argument_path("/y/a%%b.lynx", Some(&exists)), "/y/a%%b.lynx");
        assert_eq!(file_argument_path("/z/none%%.lynx", Some(&exists)), "/z/none%%.lynx");
        assert_eq!(file_argument_path("/x/plain.lynx", Some(&exists)), "/x/plain.lynx");
    }

    #[test]
    fn versions_and_misc() {
        assert_eq!(compare_versions("0.1.10", "0.1.9"), 1);
        assert_eq!(compare_versions("0.1.25-alpha", "0.1.25"), 0);
        assert_eq!(compare_versions("", "0.0.0"), 0);
        assert!(saved_by_newer_version("0.1.30", "0.1.29"));
        assert!(!saved_by_newer_version("", "0.1.29"));
        // Port of the "savedBy" part of tests/Beta190vrTests.inc: bare numbers, a stage suffix never counts.
        assert!(compare_versions("0.1.34-beta", "0.1.33-alpha") > 0);
        assert_eq!(compare_versions("0.1.34", "0.1.34-beta"), 0);
        assert!(saved_by_newer_version("0.1.34", "0.1.33"));
        assert!(!saved_by_newer_version("0.1.33", "0.1.34"));
        assert_eq!(family_of("Song_3", None), "Song");
        let mut n = 0;
        assert_eq!(family_of("Song_3", Some(&mut n)), "Song");
        assert_eq!(n, 3);
        assert_eq!(family_of("Mix_v2", None), "Mix_v2");
        assert_eq!(copy_name(&Entry { name: "Song (autosaved on 2026-10-20 at 14h19)".into(), kind: Kind::Autosaved, ..Default::default() }, "Song"), "Song (copy)");
        let mut unit = 0;
        assert_eq!(ago_value(59, &mut unit), 0);
        assert_eq!(unit, 0);
        assert_eq!(ago_value(3600, &mut unit), 1);
        assert_eq!(unit, 1);
        assert_eq!(ago_value(2 * 86400, &mut unit), 2);
        assert_eq!(unit, 2);
        assert!(is_temporary_save_name("Song_temp1a2b"));
        assert!(!is_temporary_save_name("Song_temp"));
        assert!(!is_temporary_save_name("Song_temp123456789"));
        let labels = labels_from_text("Song_2\tMix\n\nBad\n");
        assert_eq!(labels.get("Song_2").map(String::as_str), Some("Mix"));
        assert_eq!(labels_to_text(&labels), "Song_2\tMix\n");
    }

    // Port of tests/Versions190apTests.inc.
    #[test]
    fn versions190ap_family_follows_save_new_version() {
        let mut n = 0;
        assert_eq!(family_of("Song", Some(&mut n)), "Song");
        assert_eq!(n, 1);
        assert_eq!(family_of("Song_2", Some(&mut n)), "Song");
        assert_eq!(n, 2);
        assert_eq!(family_of("Song_17", Some(&mut n)), "Song");
        assert_eq!(n, 17);
        assert_eq!(family_of("Mix_v2", Some(&mut n)), "Mix_v2");
        assert_eq!(n, 1);
        assert_eq!(family_of("_5", Some(&mut n)), "_5");
        assert_eq!(n, 1);
        assert_eq!(family_of("Song_", Some(&mut n)), "Song_");
        assert_eq!(n, 1);
        let next = next_version_name("Song_2", None);
        assert_eq!(family_of(&next, Some(&mut n)), "Song");
        assert_eq!(n, 3);
        let next_mix = next_version_name("Mix_v2", None);
        assert_eq!(family_of(&next_mix, Some(&mut n)), "Mix_v2");
        assert_eq!(n, 2);
    }

    #[test]
    fn versions190ap_list_has_versions_and_backups_newest_first() {
        use super::versions::{list, FileInfo, Labels};
        let fi = |name: &str, time: i64, size: i64| FileInfo { name: name.into(), time, size };
        let project = vec![
            fi("Song", 100, 10),
            fi("Song_2", 300, 20),
            fi("Song_3", 500, 30),
            fi("Songs", 900, 1),
            fi("Song_v2", 901, 1),
            fi("Other_2", 902, 1),
        ];
        let backups = vec![
            fi("Song_3 (autosaved on 2026-10-20 at 14h19)", 600, 31),
            fi("Song_2 (overwritten on 2026-10-20 at 13h00)", 400, 21),
            fi("Song (2026-10-16 19.50.03)", 50, 9),
            fi("Other (autosaved on 2026-10-20 at 14h19)", 700, 5),
            fi("Song_3 (autosaved on 2026-10-20 at 14h19)_2", 610, 32),
            fi("Song_4 (autosaved on 2026-10-20 at 15h00)", 800, 5),
        ];
        let mut vl = Labels::new();
        vl.insert("Song_2".into(), "before the new drop".into());
        let mut bl = Labels::new();
        bl.insert("Song_3 (autosaved on 2026-10-20 at 14h19)".into(), "good bass".into());
        let all = list(&project, &backups, "Song_3", true, &vl, &bl);
        assert_eq!(all.len(), 7);
        assert_eq!(all[0].name, "Song_3 (autosaved on 2026-10-20 at 14h19)_2");
        assert_eq!(all[0].kind, Kind::Autosaved);
        assert_eq!(all[1].name, "Song_3 (autosaved on 2026-10-20 at 14h19)");
        assert_eq!(all[1].label, "good bass");
        assert_eq!(all[1].size, 31);
        assert_eq!(all[2].name, "Song_3");
        assert_eq!(all[2].kind, Kind::Version);
        assert!(all[2].current);
        assert_eq!(all[2].number, 3);
        assert_eq!(all[3].kind, Kind::Overwritten);
        assert!(!all[3].current);
        assert_eq!(all[4].name, "Song_2");
        assert_eq!(all[4].label, "before the new drop");
        assert_eq!(all[4].number, 2);
        assert!(!all[4].current);
        assert_eq!(all[5].name, "Song");
        assert_eq!(all[5].number, 1);
        assert_eq!(all[6].name, "Song (2026-10-16 19.50.03)");
        assert_eq!(all[6].kind, Kind::Autosaved);

        let empty = Labels::new();
        let fresh = list(
            &project,
            &[
                fi("untitled (autosaved on 2026-10-20 at 14h19)", 5, 1),
                fi("Song (autosaved on 2026-10-20 at 14h19)", 6, 1),
            ],
            "untitled",
            false,
            &empty,
            &empty,
        );
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].name, "untitled (autosaved on 2026-10-20 at 14h19)");
        assert!(list(&[], &[], "Song", true, &empty, &empty).is_empty());
    }

    #[test]
    fn versions190ap_labels_live_beside_the_files() {
        use super::versions::{clean_label, labels_file_name, pruned, Labels};
        assert_eq!(labels_file_name("Song"), "Song.version-labels.txt");
        assert_eq!(clean_label("  two\tlines\nhere \r\n"), "two lines here");
        assert!(clean_label(" \t ").is_empty());
        assert_eq!(clean_label(&"x".repeat(200)).len(), 80);
        let accents = "\u{e9}".repeat(60);
        let cut = clean_label(&accents);
        assert_eq!(cut.len(), 80);
        assert_eq!(cut.len() % 2, 0);
        let odd = format!("a{accents}");
        assert_eq!(clean_label(&odd).len(), 79);

        let mut labels = Labels::new();
        labels.insert("Song_2".into(), "before the drop".into());
        labels.insert("Song (autosaved on 2026-10-20 at 14h19)".into(), " mix  A ".into());
        labels.insert("Song_3".into(), "   ".into());
        labels.insert("bad\tname".into(), "x".into());
        let text = labels_to_text(&labels);
        assert_eq!(text, "Song (autosaved on 2026-10-20 at 14h19)\tmix  A\nSong_2\tbefore the drop\n");
        let back = labels_from_text(&text);
        assert_eq!(back.len(), 2);
        assert_eq!(back.get("Song_2").map(String::as_str), Some("before the drop"));
        assert_eq!(back.get("Song (autosaved on 2026-10-20 at 14h19)").map(String::as_str), Some("mix  A"));
        assert_eq!(labels_from_text(&labels_to_text(&back)), back);

        let loose = labels_from_text("Song_2\tone\r\nno tab here\r\n\tno name\r\nSong_3\t\r\nSong_4\tfour");
        assert_eq!(loose.len(), 2);
        assert_eq!(loose.get("Song_2").map(String::as_str), Some("one"));
        assert_eq!(loose.get("Song_4").map(String::as_str), Some("four"));
        assert!(labels_from_text("").is_empty());

        let kept = pruned(&back, Some(&|name| name == "Song_2"));
        assert_eq!(kept.len(), 1);
        assert!(kept.contains_key("Song_2"));
    }

    #[test]
    fn versions190ap_a_labelled_backup_is_not_rotated_away() {
        use super::versions::{without_labelled, Labels};
        let files = vec![
            BackupFile { name: "Song (autosaved on 2026-10-20 at 10h00)".into(), time: 100 },
            BackupFile { name: "Song (autosaved on 2026-10-20 at 09h00)".into(), time: 90 },
            BackupFile { name: "Song (autosaved on 2026-10-20 at 08h00)".into(), time: 80 },
            BackupFile { name: "Song (autosaved on 2026-10-20 at 07h00)".into(), time: 70 },
        ];
        assert_eq!(
            backups_to_remove(&without_labelled(&files, &Labels::new()), "Song", 2),
            backups_to_remove(&files, "Song", 2)
        );
        let mut labels = Labels::new();
        labels.insert("Song (autosaved on 2026-10-20 at 07h00)".into(), "keep this".into());
        labels.insert("Song (autosaved on 2026-10-20 at 08h00)".into(), "  ".into());
        let gone = backups_to_remove(&without_labelled(&files, &labels), "Song", 2);
        assert_eq!(gone, vec!["Song (autosaved on 2026-10-20 at 08h00)"]);
    }

    #[test]
    fn versions190ap_copy_names_and_ages() {
        let mut e = Entry { name: "Song_2".into(), ..Default::default() };
        assert_eq!(copy_name(&e, "Song_3"), "Song_2 (copy)");
        e.kind = Kind::Autosaved;
        e.name = "Song_3 (autosaved on 2026-10-20 at 14h19)".into();
        assert_eq!(copy_name(&e, "Song_3"), "Song_3 (copy)");
        e.name = "Song_3 (autosaved on 2026-10-20 at 14h19)_2".into();
        assert_eq!(copy_name(&e, "Song_3"), "Song_3 (copy)");
        e.kind = Kind::Overwritten;
        e.name = "My (demo) (overwritten on 2026-10-20 at 14h19)".into();
        assert_eq!(copy_name(&e, "x"), "My (demo) (copy)");
        e.name = "Song (2026-10-16 19.50.03)".into();
        assert_eq!(copy_name(&e, "x"), "Song (copy)");
        e.name = "My (demo)".into();
        assert_eq!(copy_name(&e, "x"), "My (demo) (copy)");

        let mut unit = -1;
        assert_eq!((ago_value(0, &mut unit), unit), (0, 0));
        assert_eq!((ago_value(-50, &mut unit), unit), (0, 0));
        assert_eq!((ago_value(59, &mut unit), unit), (0, 0));
        assert_eq!((ago_value(125, &mut unit), unit), (2, 0));
        assert_eq!((ago_value(3599, &mut unit), unit), (59, 0));
        assert_eq!((ago_value(3600, &mut unit), unit), (1, 1));
        assert_eq!((ago_value(47 * 3600, &mut unit), unit), (47, 1));
        assert_eq!((ago_value(48 * 3600, &mut unit), unit), (2, 2));
    }
}

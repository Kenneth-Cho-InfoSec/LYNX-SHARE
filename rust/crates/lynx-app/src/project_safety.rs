//! Pure project-safety logic ported from `src/core/ProjectSafety.cpp`.
//! Backup naming/rotation, crash-recovery markers, version naming, path helpers and
//! command-line file-argument parsing. No JUCE, no filesystem.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::mixer::{EffectSlot, PatcherDoc};
use lynx_core::song::Song;

/// FL's project-data recording folder, relative to the project file's folder.
pub const RECORDED_SUBFOLDER: &str = "Audio/Recorded";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupKind {
    Autosaved,
    Overwritten,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupFile {
    pub name: String,
    pub time: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SessionMarker {
    pub start_ms: i64,
    pub pid: u32,
    pub process_start: u64,
    pub legacy: bool,
}

fn kind_word(kind: BackupKind) -> &'static str {
    match kind {
        BackupKind::Overwritten => "overwritten",
        BackupKind::Autosaved => "autosaved",
    }
}

fn lower(s: &str) -> String {
    s.chars().flat_map(|c| c.to_lowercase()).collect()
}

fn is_ascii_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

fn version_suffix(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 && is_ascii_digit(bytes[i - 1]) {
        i -= 1;
    }
    if i == bytes.len() || i < 2 || bytes[i - 1] != b'_' {
        return None;
    }
    Some(i - 1)
}

fn is_new_stamp(rest: &str) -> bool {
    let mut body = rest.to_string();
    if let Some(v) = version_suffix(&body) {
        body.truncate(v);
    }
    for kind in [BackupKind::Autosaved, BackupKind::Overwritten] {
        let head = format!(" ({} on ", kind_word(kind));
        let pattern = "dddd-dd-dd at ddhdd)";
        if body.len() != head.len() + pattern.len() || !body.starts_with(&head) {
            continue;
        }
        let mut ok = true;
        let tail = &body[head.len()..];
        let pbytes = pattern.as_bytes();
        let tbytes = tail.as_bytes();
        for i in 0..pattern.len() {
            let c = tbytes[i] as char;
            ok = if pbytes[i] == b'd' { c.is_ascii_digit() } else { tbytes[i] == pbytes[i] };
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

fn backups_of(files: &[BackupFile], stem: &str) -> Vec<BackupFile> {
    let mut mine: Vec<BackupFile> = files
        .iter()
        .filter(|f| is_backup_of(&f.name, stem))
        .cloned()
        .collect();
    mine.sort_by(|a, b| a.time.cmp(&b.time).then_with(|| a.name.cmp(&b.name)));
    mine
}

fn separator_of(path: &str) -> char {
    if path.contains('\\') && !path.contains('/') { '\\' } else { '/' }
}

pub fn backup_name(stem: &str, kind: BackupKind, year: i32, month: i32, day: i32, hour: i32, minute: i32) -> String {
    format!("{stem} ({} on {year:04}-{month:02}-{day:02} at {hour:02}h{minute:02})", kind_word(kind))
}

fn prefs_is_backup_of(name: &str, stem: &str) -> bool {
    if name == stem {
        return true;
    }
    // stem + " (YYYY-MM-DD HH.MM.SS)"
    const STAMP_LEN: usize = 22;
    if name.len() != stem.len() + STAMP_LEN || !name.starts_with(stem) {
        return false;
    }
    let stamp = &name[stem.len()..];
    let pattern = b" (dddd-dd-dd dd.dd.dd)";
    let sb = stamp.as_bytes();
    if sb.len() != pattern.len() {
        return false;
    }
    for i in 0..pattern.len() {
        let ok = if pattern[i] == b'd' { sb[i].is_ascii_digit() } else { sb[i] == pattern[i] };
        if !ok {
            return false;
        }
    }
    true
}

pub fn is_backup_of(name: &str, stem: &str) -> bool {
    if prefs_is_backup_of(name, stem) {
        return true;
    }
    name.len() > stem.len() && name.starts_with(stem) && is_new_stamp(&name[stem.len()..])
}

pub fn backup_kind(name: &str) -> BackupKind {
    if name.contains(" (overwritten on ") {
        BackupKind::Overwritten
    } else {
        BackupKind::Autosaved
    }
}

pub fn backups_to_remove(files: &[BackupFile], stem: &str, keep: i32) -> Vec<String> {
    let mine = backups_of(files, stem);
    let k = std::cmp::max(1, keep) as usize;
    let mut gone = Vec::new();
    let mut i: usize = 0;
    while i + k < mine.len() {
        gone.push(mine[i].name.clone());
        i += 1;
    }
    gone
}

pub fn newest_backup(files: &[BackupFile], stem: &str, include_overwritten: bool) -> String {
    let mine = backups_of(files, stem);
    for f in mine.iter().rev() {
        if include_overwritten || backup_kind(&f.name) != BackupKind::Overwritten {
            return f.name.clone();
        }
    }
    String::new()
}

pub fn crash_recovery_candidate(files: &[BackupFile], session_start: i64) -> String {
    let mut best: Option<&BackupFile> = None;
    for f in files {
        if f.time >= session_start
            && backup_kind(&f.name) != BackupKind::Overwritten
            && !is_temporary_save_name(&f.name)
            && (best.is_none()
                || f.time > best.unwrap().time
                || (f.time == best.unwrap().time && f.name > best.unwrap().name))
        {
            best = Some(f);
        }
    }
    best.map(|f| f.name.clone()).unwrap_or_default()
}

pub fn session_marker_text(start_ms: i64, pid: u32, process_start: u64) -> String {
    format!("start={start_ms}\npid={pid}\nprocessStart={process_start}\n")
}

pub fn parse_session_marker(text: &str, out: &mut SessionMarker) -> bool {
    *out = SessionMarker::default();
    let value = |key: &str| -> String {
        let Some(at) = text.find(key) else { return String::new(); };
        let from = at + key.len();
        let rest = &text[from..];
        let end = rest.find('\n').unwrap_or(rest.len());
        rest[..end].to_string()
    };
    if !text.contains("start=") {
        // older LYNX's marker: the start time alone
        let first = text.chars().position(|c| c.is_ascii_digit());
        let Some(first) = first else { return false; };
        let digits: String = text[first..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        let Ok(v) = digits.parse::<i64>() else { return false; };
        out.start_ms = v;
        out.legacy = true;
        return true;
    }
    let Ok(start_ms) = value("start=").parse::<i64>() else { return false; };
    let Ok(pid) = value("pid=").parse::<u32>() else { return false; };
    let ps = value("processStart=");
    let process_start = if ps.is_empty() { 0 } else {
        let Ok(v) = ps.parse::<u64>() else { return false; };
        v
    };
    out.start_ms = start_ms;
    out.pid = pid;
    out.process_start = process_start;
    true
}

pub fn newest_ended_session(markers: &[SessionMarker], running: Option<&dyn Fn(u32, u64) -> bool>) -> i64 {
    let mut newest: i64 = -1;
    for m in markers {
        let is_running = match running {
            Some(f) => f(m.pid, m.process_start),
            None => false,
        };
        if m.legacy || running.is_none() || !is_running {
            newest = newest.max(m.start_ms);
        }
    }
    newest
}

pub fn is_temporary_save_name(name: &str) -> bool {
    let Some(at) = name.rfind("_temp") else { return false; };
    let digits = name.len() - (at + 5);
    if !(1..=8).contains(&digits) {
        return false;
    }
    name[at + 5..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn unique_name(stem: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(stem) {
        return stem.to_string();
    }
    let mut n = 2i32;
    loop {
        let name = format!("{stem}_{n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

pub fn next_version_name(stem: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let mut base = stem.to_string();
    let mut n: i64 = 1;
    if let Some(v) = version_suffix(stem) {
        if stem.len() - v <= 10 {
            if let Ok(parsed) = stem[v + 1..].parse::<i64>() {
                n = parsed;
                base = stem[..v].to_string();
            }
        }
    }
    loop {
        n += 1;
        let name = format!("{base}_{n}");
        if !taken(&name) {
            return name;
        }
    }
}

pub fn recording_name(project_stem: &str, year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32, insert_name: &str) -> String {
    let stamp = format!("{year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}");
    let mut name = format!("{}_{stamp}", if project_stem.is_empty() { "untitled" } else { project_stem });
    if !insert_name.is_empty() {
        name.push('_');
        name.push_str(insert_name);
    }
    name
}

pub fn same_path(a: &str, b: &str) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() != bc.len() {
        return false;
    }
    for i in 0..ac.len() {
        let mut x = ac[i];
        let mut y = bc[i];
        if x == '\\' { x = '/'; }
        if y == '\\' { y = '/'; }
        if x.to_lowercase().next() != y.to_lowercase().next() {
            return false;
        }
    }
    true
}

pub fn is_relative_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return false;
    }
    if bytes.len() >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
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
    let sep = separator_of(folder);
    let mut rel = relative.to_string().replace(['/', '\\'], &sep.to_string());
    while rel.starts_with(sep) {
        rel.remove(0);
    }
    if folder.ends_with('/') || folder.ends_with('\\') {
        format!("{folder}{rel}")
    } else {
        format!("{folder}{sep}{rel}")
    }
}

pub fn unused_recordings(recorded: &[String], referenced: &[String]) -> Vec<String> {
    let mut unused: Vec<String> = Vec::new();
    for file in recorded {
        if file.is_empty() {
            continue;
        }
        let in_ref = referenced.iter().any(|o| same_path(file, o));
        let in_unused = unused.iter().any(|o| same_path(file, o));
        if in_ref || in_unused {
            continue;
        }
        unused.push(file.clone());
    }
    unused
}

// --- sample paths (`referencedSamples` / `packagePlan` / `resolveProjectSamples`, ProjectSafety.cpp) ---
// The walk over a song's samples is `MissingFiles.cpp`'s `forEachSample` (channels, zones, stand-ins,
// freeze stems, the Video Player's video, Patcher graphs, video tracks, mixer effects); the Video
// Player's path lives inside its plugin state, read/written via `lynx-core-j`'s video_player.

fn uses_channel_sample(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Granulizer
            | InstrumentKind::Wavetraveller
            | InstrumentKind::Fruityslicer
            | InstrumentKind::Slicex
            | InstrumentKind::Threeosc
            | InstrumentKind::Soundfont
    )
}

/// Lower-case, one kind of separator, no trailing separator: two spellings of the same path compare equal.
fn path_key(path: &str) -> String {
    let mut key: String = path
        .chars()
        .map(|c| if c == '\\' || c == '/' { '/' } else { c.to_ascii_lowercase() })
        .collect();
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    key
}

/// The last component of a path ('\\' and '/' both separate; trailing separators dropped).
pub fn path_file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    }
}

fn collect_channel(c: &ChannelDef, out: &mut Vec<String>) {
    if uses_channel_sample(c.instrument) && !c.sample_path.is_empty() {
        out.push(c.sample_path.clone());
    }
    if c.instrument != InstrumentKind::Flkeys {
        for z in &c.zones {
            if !z.path.is_empty() {
                out.push(z.path.clone());
            }
        }
    }
    for s in &c.stand_ins {
        if !s.path.is_empty() {
            out.push(s.path.clone());
        }
    }
    for s in &c.freeze.stems {
        if !s.path.is_empty() {
            out.push(s.path.clone());
        }
    }
    if c.instrument == InstrumentKind::Videoplayer {
        if let Some(vs) = lynx_core_j::video_player::read(c.plugin_state.vec()) {
            if !vs.path.is_empty() {
                out.push(vs.path);
            }
        }
    }
    collect_doc(&c.patcher, out);
}

fn collect_slot(slot: &EffectSlot, out: &mut Vec<String>) {
    if !slot.sample_path.is_empty() {
        out.push(slot.sample_path.clone());
    }
    for branch in &slot.branches {
        for child in &branch.chain {
            collect_slot(child, out);
        }
    }
    collect_doc(&slot.patcher, out);
}

fn collect_doc(doc: &PatcherDoc, out: &mut Vec<String>) {
    for n in doc.nodes.vec() {
        if n.generator {
            collect_channel(&n.channel, out);
        } else {
            collect_slot(&n.effect, out);
        }
        for h in &n.bus_heads {
            if let Some(head) = &h.head {
                collect_slot(head, out);
            }
        }
    }
}

fn for_each_sample_mut(song: &mut Song, f: &mut dyn FnMut(&mut String)) {
    fn channel_mut(c: &mut ChannelDef, f: &mut dyn FnMut(&mut String)) {
        if uses_channel_sample(c.instrument) {
            f(&mut c.sample_path);
        }
        if c.instrument != InstrumentKind::Flkeys {
            for z in &mut c.zones {
                f(&mut z.path);
            }
        }
        for s in &mut c.stand_ins {
            f(&mut s.path);
        }
        for s in &mut c.freeze.stems {
            f(&mut s.path);
        }
        if c.instrument == InstrumentKind::Videoplayer {
            if let Some(mut vs) = lynx_core_j::video_player::read(c.plugin_state.vec()) {
                if !vs.path.is_empty() {
                    let mut path = vs.path.clone();
                    f(&mut path);
                    if path != vs.path {
                        vs.path = path;
                        c.plugin_state = CowVector::from(lynx_core_j::video_player::write(&vs));
                    }
                }
            }
        }
        doc_mut(&mut c.patcher, f);
    }
    fn slot_mut(slot: &mut EffectSlot, f: &mut dyn FnMut(&mut String)) {
        f(&mut slot.sample_path);
        for branch in &mut slot.branches {
            for child in &mut branch.chain {
                slot_mut(child, f);
            }
        }
        doc_mut(&mut slot.patcher, f);
    }
    fn doc_mut(doc: &mut PatcherDoc, f: &mut dyn FnMut(&mut String)) {
        for n in doc.nodes.edit() {
            if n.generator {
                channel_mut(&mut n.channel, f);
            } else {
                slot_mut(&mut n.effect, f);
            }
            for h in &mut n.bus_heads {
                if let Some(head) = &mut h.head {
                    slot_mut(head, f);
                }
            }
        }
    }
    for c in song.channels.edit() {
        channel_mut(c, f);
    }
    for track in &mut song.video_tracks {
        for clip in &mut track.clips {
            f(&mut clip.path);
        }
    }
    for track in song.mixer.edit() {
        for s in &mut track.stand_ins {
            f(&mut s.path);
        }
        for slot in track.effects.edit() {
            slot_mut(slot, f);
        }
    }
}

/// Every user sample file `song` references, once each (by path key), in project order.
pub fn referenced_samples(song: &Song) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for c in song.channels.vec() {
        collect_channel(c, &mut all);
    }
    for track in &song.video_tracks {
        for clip in &track.clips {
            if !clip.path.is_empty() {
                all.push(clip.path.clone());
            }
        }
    }
    for track in song.mixer.vec() {
        for s in &track.stand_ins {
            if !s.path.is_empty() {
                all.push(s.path.clone());
            }
        }
        for slot in track.effects.vec() {
            collect_slot(slot, &mut all);
        }
    }
    let mut paths: Vec<String> = Vec::new();
    for p in all {
        if !paths.iter().any(|q| path_key(q) == path_key(&p)) {
            paths.push(p);
        }
    }
    paths
}

/// Points the song's samples to their place in a package: each referenced file -> "<subfolder>/<file name>",
/// file names made unique ("kick.wav", "kick_2.wav") when different files share one (case-insensitively).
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
        let taken = |s: &str| used.contains(&lower(&format!("{s}{ext}")));
        let name = format!("{}{ext}", unique_name(stem, &taken));
        used.insert(lower(&name));
        plan.insert(path, if subfolder.is_empty() { name } else { format!("{subfolder}/{name}") });
    }
    plan
}

/// Points the song's samples at their found copies: original path -> found path (case and separators
/// ignored). Returns how many references changed. (`MissingFiles.cpp`'s `applyRelocations`.)
pub fn apply_relocations(song: &mut Song, relocations: &BTreeMap<String, String>) -> i32 {
    if relocations.is_empty() {
        return 0;
    }
    let by_key: BTreeMap<String, String> =
        relocations.iter().map(|(from, to)| (path_key(from), to.clone())).collect();
    let mut changed = 0;
    for_each_sample_mut(song, &mut |path| {
        if path.is_empty() {
            return;
        }
        if let Some(to) = by_key.get(&path_key(path)) {
            if *to != *path {
                *path = to.clone();
                changed += 1;
            }
        }
    });
    changed
}

/// After loading a project from `project_folder`: relative sample paths become paths inside that folder,
/// and samples missing where the project saved them are looked for next to the project (the folder itself,
/// then "samples", "Samples", "Audio", "Audio/Recorded") by file name. Returns how many references changed.
pub fn resolve_project_samples(song: &mut Song, project_folder: &str, file_exists: &dyn Fn(&str) -> bool) -> i32 {
    if project_folder.is_empty() {
        return 0;
    }
    let mut moves: BTreeMap<String, String> = BTreeMap::new();
    for path in referenced_samples(song) {
        if is_relative_path(&path) {
            moves.insert(path.clone(), join_path(project_folder, &path));
            continue;
        }
        if file_exists(&path) {
            continue;
        }
        let file = path_file_name(&path);
        if file.is_empty() {
            continue;
        }
        for sub in ["", "samples", "Samples", "Audio", "Audio/Recorded"] {
            let folder = if sub.is_empty() { project_folder.to_string() } else { join_path(project_folder, sub) };
            let candidate = join_path(&folder, file);
            if file_exists(&candidate) {
                moves.insert(path.clone(), candidate);
                break;
            }
        }
    }
    if moves.is_empty() { 0 } else { apply_relocations(song, &moves) }
}

pub fn compare_versions(a: &str, b: &str) -> i32 {
    fn numbers(v: &str) -> Vec<i64> {
        let mut parts: Vec<i64> = Vec::new();
        let mut n: i64 = 0;
        let mut in_number = false;
        for c in v.chars() {
            if c.is_ascii_digit() {
                n = (n * 10 + (c as i64 - '0' as i64)).min(1_000_000_000);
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
    let m = x.len().max(y.len());
    for i in 0..m {
        let p = *x.get(i).unwrap_or(&0);
        let q = *y.get(i).unwrap_or(&0);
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
    let lower_name = name.to_ascii_lowercase();
    let lower_ext = extension.to_ascii_lowercase();
    if lower_name.len() >= lower_ext.len() && lower_name.ends_with(&lower_ext) {
        return name.to_string();
    }
    format!("{name}{extension}")
}

pub fn is_desktop_field_code(argument: &str) -> bool {
    let b = argument.as_bytes();
    b.len() == 2 && b[0] == b'%' && b"fFuUickdDnNvm".contains(&b[1])
}

pub fn is_file_argument(argument: &str) -> bool {
    !argument.is_empty() && !argument.starts_with('-') && !is_desktop_field_code(argument)
}

pub fn file_argument_path(argument: &str, exists: &dyn Fn(&str) -> bool) -> String {
    if !argument.contains("%%") || exists(argument) {
        return argument.to_string();
    }
    let mut unescaped = String::new();
    let bytes = argument.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        unescaped.push(bytes[i] as char);
        if bytes[i] == b'%' && i + 1 < bytes.len() && bytes[i + 1] == b'%' {
            i += 1;
        }
        i += 1;
    }
    if exists(&unescaped) { unescaped } else { argument.to_string() }
}

pub fn startup_file_argument(arguments: &[String]) -> i32 {
    let mut i: usize = 0;
    while i < arguments.len() && is_desktop_field_code(&arguments[i]) {
        i += 1;
    }
    if i < arguments.len() && is_file_argument(&arguments[i]) {
        i as i32
    } else {
        -1
    }
}

pub fn files_in_command_line(command_line: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    let mut in_token = false;
    let chars: Vec<char> = command_line.chars().collect();
    let mut i: usize = 0;
    let mut finish = |token: &mut String, in_token: &mut bool, files: &mut Vec<String>| {
        if *in_token && is_file_argument(token) {
            files.push(token.clone());
        }
        token.clear();
        *in_token = false;
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '"' {
            token.push('"');
            in_token = true;
            i += 2;
            continue;
        } else if c == '"' {
            quoted = !quoted;
            in_token = true;
        } else if c == ' ' && !quoted {
            finish(&mut token, &mut in_token, &mut files);
        } else {
            token.push(c);
            in_token = true;
        }
        i += 1;
    }
    finish(&mut token, &mut in_token, &mut files);
    files
}

pub mod versions {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct FileInfo {
        pub name: String,
        pub time: i64,
        pub size: i64,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Kind {
        Version,
        Autosaved,
        Overwritten,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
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

    pub fn family_of(stem: &str, mut number: Option<&mut i32>) -> String {
        if let Some(n) = number.as_deref_mut() {
            *n = 1;
        }
        let Some(v) = version_suffix(stem) else { return stem.to_string(); };
        if stem.len() - v > 10 {
            return stem.to_string();
        }
        if let Some(n) = number {
            if let Ok(parsed) = stem[v + 1..].parse::<i64>() {
                *n = parsed.min(2_000_000_000) as i32;
            }
        }
        stem[..v].to_string()
    }

    pub fn list(
        project_folder: &[FileInfo],
        backup_folder: &[FileInfo],
        current_stem: &str,
        current_is_saved: bool,
        version_labels: &Labels,
        backup_labels: &Labels,
    ) -> Vec<Entry> {
        let mut out: Vec<Entry> = Vec::new();
        let family = family_of(current_stem, None);
        let label_of = |labels: &Labels, name: &str| -> String {
            labels.get(name).cloned().unwrap_or_default()
        };
        let mut members: BTreeSet<String> = BTreeSet::new();
        members.insert(current_stem.to_string());
        if current_is_saved {
            for f in project_folder {
                let mut number: i32 = 1;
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
            let mut matched = false;
            for m in &members {
                if is_backup_of(&f.name, m) {
                    matched = true;
                    break;
                }
            }
            if !matched {
                continue;
            }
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
        out.sort_by(|a, b| {
            if a.time != b.time {
                return b.time.cmp(&a.time);
            }
            if a.kind != b.kind {
                return (a.kind as i32).cmp(&(b.kind as i32));
            }
            b.name.cmp(&a.name)
        });
        out
    }

    pub fn labels_file_name(family: &str) -> String {
        format!("{family}.version-labels.txt")
    }

    pub fn clean_label(text: &str) -> String {
        let mut s = String::new();
        for c in text.chars() {
            s.push(if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c });
        }
        let trimmed = s.trim().to_string();
        if trimmed.is_empty() {
            return String::new();
        }
        // cap at 80 bytes, not inside a UTF-8 char
        if trimmed.len() <= 80 {
            return trimmed;
        }
        let mut cut: usize = 80;
        let bytes = trimmed.as_bytes();
        while cut > 0 && (bytes[cut] & 0xC0) == 0x80 {
            cut -= 1;
        }
        trimmed[..cut].to_string()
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
        let mut at: usize = 0;
        let bytes = text.as_bytes();
        while at < bytes.len() {
            let mut end = at;
            while end < bytes.len() && bytes[end] != b'\n' { end += 1; }
            let mut line = &text[at..end];
            at = end + 1;
            if line.ends_with('\r') {
                line = &line[..line.len() - 1];
            }
            let Some(tab) = line.find('\t') else { continue; };
            if tab == 0 { continue; }
            let label = clean_label(&line[tab + 1..]);
            if !label.is_empty() {
                labels.insert(line[..tab].to_string(), label);
            }
        }
        labels
    }

    pub fn pruned(labels: &Labels, exists: &dyn Fn(&str) -> bool) -> Labels {
        let mut kept = Labels::new();
        for (name, label) in labels {
            if exists(name) {
                kept.insert(name.clone(), label.clone());
            }
        }
        kept
    }

    pub fn without_labelled(files: &[BackupFile], labels: &Labels) -> Vec<BackupFile> {
        let mut out = Vec::new();
        for f in files {
            let dominated = match labels.get(&f.name) {
                Some(v) => !clean_label(v).is_empty(),
                None => false,
            };
            if !dominated {
                out.push(f.clone());
            }
        }
        out
    }

    pub fn copy_name(entry: &Entry, current_stem: &str) -> String {
        let mut base = entry.name.clone();
        if entry.kind != Kind::Version {
            let at = base.rfind(" (");
            if let Some(at) = at {
                if at > 0 {
                    let rest = &base[at + 2..];
                    let stamped = rest.starts_with("autosaved on ")
                        || rest.starts_with("overwritten on ")
                        || rest.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false);
                    if stamped {
                        base.truncate(at);
                    }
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
            return (s / 60) as i32;
        }
        if s < 2 * 86400 {
            *unit = 1;
            return (s / 3600) as i32;
        }
        *unit = 2;
        ((s / 86400).min(100000)) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::versions;

    #[test]
    fn backup_name_and_kind() {
        let n = backup_name("Song", BackupKind::Autosaved, 2026, 10, 20, 14, 19);
        assert_eq!(n, "Song (autosaved on 2026-10-20 at 14h19)");
        assert_eq!(backup_kind(&n), BackupKind::Autosaved);
        let o = backup_name("Song", BackupKind::Overwritten, 2026, 10, 20, 14, 19);
        assert_eq!(backup_kind(&o), BackupKind::Overwritten);
    }

    #[test]
    fn is_backup_of_new_and_old_forms() {
        let stem = "Night Drive";
        let new = "Night Drive (autosaved on 2026-10-20 at 14h19)";
        let old = "Night Drive (2026-10-16 19.50.03)";
        assert!(is_backup_of(new, stem));
        assert!(is_backup_of(old, stem));
        assert!(is_backup_of("Night Drive", stem)); // plain old single backup
        assert!(!is_backup_of("Other (autosaved on 2026-10-20 at 14h19)", stem));
        assert!(!is_backup_of("Night DriveX", stem));
    }

    #[test]
    fn backup_rotation_and_newest() {
        let files = vec![
            BackupFile { name: "S (autosaved on 2026-01-01 at 00h01)".into(), time: 1 },
            BackupFile { name: "S (autosaved on 2026-01-01 at 00h02)".into(), time: 2 },
            BackupFile { name: "S (overwritten on 2026-01-01 at 00h03)".into(), time: 3 },
        ];
        assert_eq!(backups_to_remove(&files, "S", 2), vec!["S (autosaved on 2026-01-01 at 00h01)"]);
        assert_eq!(newest_backup(&files, "S", true), "S (overwritten on 2026-01-01 at 00h03)");
        assert_eq!(newest_backup(&files, "S", false), "S (autosaved on 2026-01-01 at 00h02)");
    }

    #[test]
    fn crash_recovery_skips_temp_and_overwritten() {
        let files = vec![
            BackupFile { name: "S (overwritten on 2026-01-01 at 00h05)".into(), time: 5 },
            BackupFile { name: "S_temp1a2b".into(), time: 6 },
            BackupFile { name: "S (autosaved on 2026-01-01 at 00h04)".into(), time: 4 },
        ];
        assert_eq!(crash_recovery_candidate(&files, 3), "S (autosaved on 2026-01-01 at 00h04)");
        assert_eq!(crash_recovery_candidate(&files, 10), "");
    }

    #[test]
    fn session_marker_round_trip_and_legacy() {
        let text = session_marker_text(123, 456, 789);
        let mut m = SessionMarker::default();
        assert!(parse_session_marker(&text, &mut m));
        assert_eq!(m, SessionMarker { start_ms: 123, pid: 456, process_start: 789, legacy: false });
        let mut legacy = SessionMarker::default();
        assert!(parse_session_marker("999", &mut legacy));
        assert!(legacy.legacy);
        assert_eq!(legacy.start_ms, 999);
    }

    #[test]
    fn newest_ended_session_respects_running() {
        let markers = vec![
            SessionMarker { start_ms: 10, pid: 1, process_start: 11, legacy: false },
            SessionMarker { start_ms: 20, pid: 2, process_start: 22, legacy: false },
            SessionMarker { start_ms: 30, pid: 0, process_start: 0, legacy: true },
        ];
        let running = |pid: u32, _ps: u64| pid == 2;
        assert_eq!(newest_ended_session(&markers, Some(&running)), 30); // legacy counts as ended, is newest
        let markers2 = vec![
            SessionMarker { start_ms: 10, pid: 1, process_start: 11, legacy: false },
            SessionMarker { start_ms: 20, pid: 2, process_start: 22, legacy: false },
        ];
        assert_eq!(newest_ended_session(&markers2, Some(&running)), 10);
    }

    #[test]
    fn temporary_save_name() {
        assert!(is_temporary_save_name("Song_temp1a2b"));
        assert!(is_temporary_save_name("Song_tempABCDEF12"));
        assert!(!is_temporary_save_name("Song_temp"));
        assert!(!is_temporary_save_name("Song_temp123456789"));
        assert!(!is_temporary_save_name("Song_tempGG"));
    }

    #[test]
    fn unique_and_next_version_name() {
        let taken = |s: &str| s == "Song" || s == "Song_2";
        assert_eq!(unique_name("Song", &taken), "Song_3");
        assert_eq!(next_version_name("Song", &taken), "Song_3");
        assert_eq!(next_version_name("Song_2", &|s: &str| s == "Song_3"), "Song_4");
        assert_eq!(next_version_name("Mix_v2", &|_: &str| false), "Mix_v2_2");
    }

    #[test]
    fn recording_and_path_helpers() {
        assert_eq!(recording_name("Proj", 2026, 10, 20, 14, 19, 5, "Insert 1"), "Proj_2026-10-20 14-19-05_Insert 1");
        assert_eq!(recording_name("", 2026, 1, 2, 3, 4, 5, ""), "untitled_2026-01-02 03-04-05");
        assert!(same_path(r"C:\A\B.wav", "c:/a/b.wav"));
        assert!(!same_path("a.wav", "b.wav"));
        assert!(is_relative_path("samples/kick.wav"));
        assert!(!is_relative_path("/abs/kick.wav"));
        assert!(!is_relative_path("C:/x.wav"));
        assert!(!is_relative_path("https://x"));
        assert_eq!(join_path("C:\\proj", "samples\\a.wav"), "C:\\proj\\samples\\a.wav");
    }

    #[test]
    fn unused_recordings_filters_used_and_dupes() {
        let rec = vec!["a.wav".into(), "B.WAV".into(), "c.wav".into(), "".into()];
        let refs = vec!["b.wav".into()];
        assert_eq!(unused_recordings(&rec, &refs), vec!["a.wav", "c.wav"]);
    }

    #[test]
    fn compare_versions_numeric_then_suffix_ignored() {
        assert_eq!(compare_versions("0.1.10", "0.1.9"), 1);
        assert_eq!(compare_versions("0.1.25-alpha", "0.1.25"), 0);
        assert_eq!(compare_versions("", "0.0.1"), -1);
        assert!(saved_by_newer_version("0.2.0", "0.1.9"));
        assert!(!saved_by_newer_version("", "0.1.9"));
    }

    #[test]
    fn command_line_file_args() {
        assert!(is_desktop_field_code("%F"));
        assert!(!is_desktop_field_code("%%"));
        assert!(is_file_argument("song.lynx"));
        assert!(!is_file_argument("--headless"));
        assert_eq!(startup_file_argument(&["%F".into(), "song.lynx".into()]), 1);
        assert_eq!(files_in_command_line("\"a b.lynx\" c.lynx --flag"), vec!["a b.lynx".to_string(), "c.lynx".to_string()]);
        assert_eq!(file_argument_path("x%%20.lynx", &|p| p == "x%20.lynx"), "x%20.lynx");
    }

    #[test]
    fn version_labels_and_copy_name() {
        let mut labels = versions::Labels::new();
        labels.insert("Song_2".into(), "  take\tone\n".into());
        let text = versions::labels_to_text(&labels);
        assert_eq!(text, "Song_2\ttake one\n");
        let parsed = versions::labels_from_text(&text);
        assert_eq!(parsed.get("Song_2").unwrap(), "take one");
        let e = versions::Entry { name: "Song (autosaved on 2026-10-20 at 14h19)".into(), kind: versions::Kind::Autosaved, number: 0, time: 0, size: 0, current: false, label: String::new() };
        assert_eq!(versions::copy_name(&e, "Song"), "Song (copy)");
        let mut unit = 0;
        assert_eq!(versions::ago_value(90, &mut unit), 1);
        assert_eq!(unit, 0);
    }

    #[test]
    fn version_family_and_list() {
        let mut n = 0;
        assert_eq!(versions::family_of("Song_3", Some(&mut n)), "Song");
        assert_eq!(n, 3);
        assert_eq!(versions::family_of("Mix_v2", Some(&mut n)), "Mix_v2");
        let project = vec![
            versions::FileInfo { name: "Song".into(), time: 10, size: 1 },
            versions::FileInfo { name: "Song_2".into(), time: 20, size: 1 },
        ];
        let backups = vec![
            versions::FileInfo { name: "Song_2 (autosaved on 2026-01-01 at 00h01)".into(), time: 30, size: 1 },
        ];
        let list = versions::list(&project, &backups, "Song_2", true, &versions::Labels::new(), &versions::Labels::new());
        assert_eq!(list[0].name, "Song_2 (autosaved on 2026-01-01 at 00h01)");
        assert!(list.iter().any(|e| e.current && e.name == "Song_2"));
        assert!(list.iter().any(|e| e.number == 1 && e.name == "Song"));
    }

    // tests/SafetyTests118.inc: safety_paths_and_package_plan
    #[test]
    fn safety_paths_and_package_plan() {
        use lynx_core::song::channel::InstrumentKind;
        assert!(is_relative_path("samples/kick.wav") && !is_relative_path("C:\\x\\kick.wav") && !is_relative_path("/home/a.wav"));
        assert!(!is_relative_path("\\\\server\\a.wav") && !is_relative_path(""));
        assert_eq!(join_path("C:\\Projects\\Beat", "samples/kick.wav"), "C:\\Projects\\Beat\\samples\\kick.wav");
        assert_eq!(join_path("/home/u/Beat/", "samples/kick.wav"), "/home/u/Beat/samples/kick.wav");

        let mut song = Song::default();
        let mut add = |kind: InstrumentKind, path: &str| {
            let mut c = ChannelDef::default();
            c.instrument = kind;
            c.sample_path = path.to_owned();
            song.channels.push(c);
        };
        add(InstrumentKind::Sampler, "D:\\Drums\\Kick.wav");
        add(InstrumentKind::Sampler, "E:\\Other\\kick.wav"); // same file name, another file
        add(InstrumentKind::AudioClip, "D:\\Vox\\lead.flac");
        add(InstrumentKind::Sampler, "D:\\Drums\\Kick.wav"); // used twice: one entry
        add(InstrumentKind::Synth, "D:\\ignored.wav"); // not a sample user
        assert_eq!(referenced_samples(&song).len(), 3);

        let plan = package_plan(&song, "samples");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan["D:\\Drums\\Kick.wav"], "samples/Kick.wav");
        assert_eq!(plan["E:\\Other\\kick.wav"], "samples/kick_2.wav");
        assert_eq!(plan["D:\\Vox\\lead.flac"], "samples/lead.flac");

        // a package opened in /x/Beat: relative paths go inside it; a moved sample is found next to the project
        assert_eq!(apply_relocations(&mut song, &plan), 4);
        song.channels.edit()[2].sample_path = "C:\\Old place\\lead.flac".into();
        let disk = |p: &str| p == "/x/Beat/samples/Kick.wav" || p == "/x/Beat/Audio/lead.flac";
        assert_eq!(resolve_project_samples(&mut song, "/x/Beat", &disk), 4);
        assert_eq!(song.channels[0].sample_path, "/x/Beat/samples/Kick.wav");
        assert_eq!(song.channels[3].sample_path, "/x/Beat/samples/Kick.wav");
        // not on disk: still a full path for the Missing files dialog
        assert_eq!(song.channels[1].sample_path, "/x/Beat/samples/kick_2.wav");
        assert_eq!(song.channels[2].sample_path, "/x/Beat/Audio/lead.flac");
        assert_eq!(resolve_project_samples(&mut song, "/x/Beat", &disk), 0);
        assert_eq!(resolve_project_samples(&mut song, "", &disk), 0);
    }

    // The walk also covers zones (except FL Keys), effect slots/branches, Patcher nodes,
    // stand-ins, freeze stems, video tracks and the Video Player's video (MissingFiles.cpp).
    #[test]
    fn referenced_samples_walk_covers_zones_effects_and_video() {
        use lynx_core::song::channel::{InstrumentKind, SampleZone};
        use lynx_core::song::mixer::{EffectBranch, MixerTrack, PatchNode};
        use lynx_core::song::{VideoClip, VideoTrack};

        let mut song = Song::default();
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::Sampler;
        ch.sample_path = "C:\\gone\\kick.wav".into();
        ch.zones.push(SampleZone { path: "C:\\gone\\piano.wav".into(), ..Default::default() });
        song.channels.push(ch);
        let mut keys = ChannelDef::default();
        keys.instrument = InstrumentKind::Flkeys;
        keys.zones.push(SampleZone { path: "C:\\gone\\flkeys.wav".into(), ..Default::default() });
        song.channels.push(keys);
        let mut fx = EffectSlot::default();
        fx.sample_path = "C:\\gone\\tune.wav".into();
        let mut parallel = EffectSlot::default();
        parallel.branches.push(EffectBranch { chain: vec![fx], gain: 1.0 });
        let mut gen_node = PatchNode::default();
        gen_node.generator = true;
        gen_node.channel.instrument = InstrumentKind::Sampler;
        gen_node.channel.sample_path = "C:\\gone\\inpatcher.wav".into();
        parallel.patcher.nodes.push(gen_node);
        song.mixer = CowVector::from_vec(vec![MixerTrack::default()]);
        song.mixer.edit()[0].effects.push(parallel);
        let mut track = VideoTrack::default();
        track.clips.push(VideoClip { path: "C:\\gone\\scene.mov".into(), ..Default::default() });
        song.video_tracks.push(track);

        let refs = referenced_samples(&song);
        for want in ["C:\\gone\\kick.wav", "C:\\gone\\piano.wav", "C:\\gone\\tune.wav", "C:\\gone\\inpatcher.wav", "C:\\gone\\scene.mov"] {
            assert!(refs.iter().any(|p| p == want), "missing {want}: {refs:?}");
        }
        assert!(!refs.iter().any(|p| p.contains("flkeys")), "{refs:?}");

        let moves: BTreeMap<String, String> =
            refs.iter().map(|p| (p.clone(), format!("/here/{}", path_file_name(p)))).collect();
        assert_eq!(apply_relocations(&mut song, &moves), 5);
        assert_eq!(apply_relocations(&mut song, &moves), 0);
    }

    // tests/SafetyTests118.inc: safety_project_extension_and_open_requests + safety_desktop_field_codes_190sq (file-arg half)
    #[test]
    fn safety_project_extension_and_open_requests() {
        assert_eq!(with_project_extension("beat", ".lynx"), "beat.lynx");
        assert_eq!(with_project_extension("beat.v2", ".lynx"), "beat.v2.lynx");
        assert_eq!(with_project_extension("beat.lynx", ".lynx"), "beat.lynx");
        assert_eq!(with_project_extension("BEAT.LYNX", ".lynx"), "BEAT.LYNX");
        assert_eq!(with_project_extension("lynx", ".lynx"), "lynx.lynx");

        assert!(is_file_argument("beat.lynx") && is_file_argument("/x/beat.lynx") && is_file_argument("C:\\x\\beat.lynx"));
        assert!(!is_file_argument("") && !is_file_argument("--lang") && !is_file_argument("-psn_0_123"));

        assert_eq!(files_in_command_line(""), Vec::<String>::new());
        assert_eq!(files_in_command_line("/x/beat.lynx"), vec!["/x/beat.lynx".to_string()]);
        assert_eq!(files_in_command_line("\"/My Beats/a b.lynx\""), vec!["/My Beats/a b.lynx".to_string()]);
        assert_eq!(files_in_command_line("\"/a b/c.lynx\" /d.lynx"), vec!["/a b/c.lynx".to_string(), "/d.lynx".to_string()]);
        assert_eq!(files_in_command_line("/say\\\"hi\\\".lynx"), vec!["/say\"hi\".lynx".to_string()]);
        assert_eq!(files_in_command_line("-psn_0_123 /x/música.lynx"), vec!["/x/música.lynx".to_string()]);

        for code in ["%f", "%F", "%u", "%U", "%i", "%c", "%k", "%d", "%D", "%n", "%N", "%v", "%m"] {
            assert!(is_desktop_field_code(code) && !is_file_argument(code), "{code}");
        }
        for name in ["%%", "%x", "%", "%FF", "a%F", "%F.lynx", "100%.lynx", "beat.lynx"] {
            assert!(!is_desktop_field_code(name), "{name}");
        }
        assert_eq!(startup_file_argument(&[]), -1);
        assert_eq!(startup_file_argument(&["%F".into()]), -1);
        assert_eq!(startup_file_argument(&["%U".into(), "%i".into(), "/x/beat.lynx".into()]), 2);
        assert_eq!(startup_file_argument(&["beat.lynx".into(), "%F".into()]), 0);
        assert_eq!(files_in_command_line("%F"), Vec::<String>::new());
        assert_eq!(files_in_command_line("%U /x/a.lynx %i"), vec!["/x/a.lynx".to_string()]);

        let exists = |p: &str| p == "/x/100% beat.lynx" || p == "/y/a%%b.lynx";
        assert_eq!(file_argument_path("/x/100%% beat.lynx", &exists), "/x/100% beat.lynx");
        assert_eq!(file_argument_path("/y/a%%b.lynx", &exists), "/y/a%%b.lynx");
        assert_eq!(file_argument_path("/z/none%%.lynx", &exists), "/z/none%%.lynx");
        assert_eq!(file_argument_path("/x/plain.lynx", &exists), "/x/plain.lynx");
    }
}

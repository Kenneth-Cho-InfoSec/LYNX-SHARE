//! Port of `src/core/ProjectSafety.h` / `.cpp`: backup names and rotation, "save new version",
//! crash recovery, sample packages and the Versions panel's naming and labels.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::cowvector::CowVector;
use lynx_core::preferences::is_backup_of as prefs_is_backup_of;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::mixer::{EffectSlot, PatcherDoc};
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
    // C++ writes startMs into `out` before the pid parse can throw: a marker with a good
    // start but no usable pid still reports its start (with the default pid) on failure.
    out.start_ms = start;
    let Some(pid) = value("pid=").and_then(leading_u64) else {
        return false;
    };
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
    // MissingFiles.cpp `pathFileName`: trailing separators go first ("dir/" names "dir")
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    }
}

/// Two spellings of the same path compare equal: lower-case, one kind of separator, no trailing
/// separator (MissingFiles.cpp `pathKey`).
fn path_key(path: &str) -> String {
    let mut key: String = path.chars().map(|c| if c == '\\' || c == '/' { '/' } else { c.to_ascii_lowercase() }).collect();
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    key
}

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

// The walk over every user sample of a song, also inside parallel branches and Patcher graphs
// (any depth): MissingFiles.cpp `forEachSample`. Templates so one walk serves collecting the
// paths (`referenced_samples`) and relinking them (`apply_relocations`).
fn slot_samples(slot: &mut EffectSlot, f: &mut impl FnMut(&mut String)) {
    f(&mut slot.sample_path);
    for branch in &mut slot.branches {
        for child in &mut branch.chain {
            slot_samples(child, f);
        }
    }
    doc_samples(&mut slot.patcher, f);
}

fn channel_samples(c: &mut ChannelDef, f: &mut impl FnMut(&mut String)) {
    if uses_channel_sample(c.instrument) {
        f(&mut c.sample_path);
    }
    if c.instrument != InstrumentKind::Flkeys {
        for z in &mut c.zones {
            f(&mut z.path);
        }
    }
    for s in &mut c.stand_ins {
        // Online Sessions' renders (round 168a)
        f(&mut s.path);
    }
    for s in &mut c.freeze.stems {
        // a frozen channel's audio (round 190ay)
        f(&mut s.path);
    }
    // the Video Player's video (its path is inside FL's state, round 190rw)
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
    doc_samples(&mut c.patcher, f);
}

fn doc_samples(doc: &mut PatcherDoc, f: &mut impl FnMut(&mut String)) {
    for n in doc.nodes.edit() {
        if n.generator {
            channel_samples(&mut n.channel, f);
        } else {
            slot_samples(&mut n.effect, f);
        }
        for h in &mut n.bus_heads {
            if let Some(head) = &mut h.head {
                slot_samples(head, f);
            }
        }
    }
}

fn for_each_sample(song: &mut Song, f: &mut impl FnMut(&mut String)) {
    for c in song.channels.edit() {
        channel_samples(c, f);
    }
    for t in &mut song.video_tracks {
        // the video tracks' files (round 190rw)
        for clip in &mut t.clips {
            f(&mut clip.path);
        }
    }
    for track in song.mixer.edit() {
        for s in &mut track.stand_ins {
            f(&mut s.path);
        }
        for slot in track.effects.edit() {
            slot_samples(slot, f);
        }
    }
}

/// Every user sample file `song` references, once each (two spellings of one path are one
/// entry), in project order: channels (sample-path instruments, zones, stand-ins, frozen
/// audio, the Video Player's video, Patcher graphs), the video tracks' clips, then the mixer
/// (stand-ins and effects, branches and Patchers included).
pub fn referenced_samples(song: &Song) -> Vec<String> {
    // the walk relinks as it goes (the Video Player's path): a copy keeps the caller's song
    let mut copy = song.clone();
    let mut paths: Vec<String> = Vec::new();
    for_each_sample(&mut copy, &mut |path| {
        if !path.is_empty() && !paths.iter().any(|p| path_key(p) == path_key(path)) {
            paths.push(path.clone());
        }
    });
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

/// Applies `moves` to every sample reference (original path -> found path, case and separators
/// ignored), also inside Patchers, branches, stand-ins, frozen audio and the video tracks;
/// returns how many references changed.
pub fn apply_relocations(song: &mut Song, moves: &BTreeMap<String, String>) -> i32 {
    let by_key: BTreeMap<String, String> = moves.iter().map(|(from, to)| (path_key(from), to.clone())).collect();
    let mut changed = 0;
    for_each_sample(song, &mut |path| {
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

    // Rea134Tests.inc `rea134_recording_names_like_fl`
    #[test]
    fn rea134_recording_names_like_fl() {
        assert_eq!(recording_name("Night Drive", 2026, 2, 1, 21, 59, 7, "Insert 9"), "Night Drive_2026-02-01 21-59-07_Insert 9");
        assert_eq!(recording_name("", 2026, 10, 23, 8, 5, 0, "Vocal"), "untitled_2026-10-23 08-05-00_Vocal");
        assert_eq!(recording_name("Song", 2026, 10, 23, 8, 5, 0, ""), "Song_2026-10-23 08-05-00");
        assert_eq!(RECORDED_SUBFOLDER, "Audio/Recorded");
    }

    // MissingFiles.cpp `forEachSample`, the walk `referencedSamples` is built on: every user
    // sample of the song, once each by path key, in walk order; `applyRelocations` relinks
    // them all (case and separators ignored).
    #[test]
    fn referenced_samples_walks_the_whole_song_like_missing_files() {
        use lynx_core::song::channel::SampleZone;
        use lynx_core::song::mixer::{BusHead, EffectBranch, PatchNode};
        use lynx_core::song::values::StandIn;
        use lynx_core::song::video::{VideoClip, VideoTrack};

        let zone = |path: &str| SampleZone { path: path.into(), ..Default::default() };
        let slot = |path: &str| EffectSlot { sample_path: path.into(), ..Default::default() };

        let mut song = Song::default();
        // a sample-path instrument: its samplePath and its zones (samplePath first)
        song.channels.push(ChannelDef {
            instrument: InstrumentKind::Soundfont,
            sample_path: "/s/font.sf2".into(),
            zones: vec![zone("/s/zone.wav"), zone("/S/ZONE.WAV")], // one path key: once
            ..Default::default()
        });
        // a synth's samplePath is not a sample user, but its zones are; FLKeys zones are not
        let mut synth = ChannelDef { instrument: InstrumentKind::Synth, sample_path: "/s/ignored.wav".into(), ..Default::default() };
        synth.zones.push(zone("/s/synth-zone.wav"));
        song.channels.push(synth);
        let mut flkeys = ChannelDef { instrument: InstrumentKind::Flkeys, ..Default::default() };
        flkeys.zones.push(zone("/s/flkeys-zone.wav"));
        song.channels.push(flkeys);
        // stand-ins and frozen audio
        let mut frozen = ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() };
        frozen.stand_ins.push(StandIn { path: "/s/standin.wav".into(), ..Default::default() });
        frozen.freeze.stems.push(StandIn { path: "/s/frozen.wav".into(), ..Default::default() });
        song.channels.push(frozen);
        // the Video Player's video (inside FL's state)
        let mut player = ChannelDef { instrument: InstrumentKind::Videoplayer, ..Default::default() };
        let settings = lynx_core_j::video_player::Settings { path: "/v/clip.mp4".into(), ..Default::default() };
        player.plugin_state = CowVector::from(lynx_core_j::video_player::write(&settings));
        song.channels.push(player);
        // a Patcher graph: a generator channel, an effect node and a bus head, all nested
        let mut patcher_channel = ChannelDef { instrument: InstrumentKind::AudioClip, sample_path: "/s/patch-chan.wav".into(), ..Default::default() };
        patcher_channel.patcher.nodes.push(PatchNode { generator: false, effect: slot("/s/patch-fx.wav"), ..Default::default() });
        let mut host = ChannelDef { instrument: InstrumentKind::Patcher, ..Default::default() };
        host.patcher.nodes.push(PatchNode {
            generator: true,
            channel: patcher_channel,
            bus_heads: vec![BusHead { bus: 0, head: Some(slot("/s/bus-head.wav")), gain: 1.0 }],
            ..Default::default()
        });
        song.channels.push(host);
        // the video tracks' clips
        song.video_tracks.push(VideoTrack {
            clips: vec![VideoClip { path: "/v/track.mp4".into(), ..Default::default() }],
            ..Default::default()
        });
        // the mixer: a track stand-in, then effects with a parallel branch child
        song.mixer.resize(1, Default::default());
        song.mixer.edit()[0].stand_ins.push(StandIn { path: "/s/mix-standin.wav".into(), ..Default::default() });
        let mut fx = slot("D:\\fx.wav");
        fx.branches.push(EffectBranch { chain: vec![slot("/s/branch.wav")], gain: 1.0 });
        song.mixer.edit()[0].effects.push(fx);
        // the same file spelled with the other separators/case: the same path key
        song.mixer.edit()[0].effects.push(slot("d:/FX.WAV"));

        let referenced = referenced_samples(&song);
        assert_eq!(
            referenced,
            vec![
                "/s/font.sf2",
                "/s/zone.wav",
                "/s/synth-zone.wav",
                "/s/standin.wav",
                "/s/frozen.wav",
                "/v/clip.mp4",
                "/s/patch-chan.wav",
                "/s/patch-fx.wav",
                "/s/bus-head.wav",
                "/v/track.mp4",
                "/s/mix-standin.wav",
                "D:\\fx.wav",
                "/s/branch.wav",
            ]
        );

        // relinking reaches every corner of the walk, by path key
        let mut moves: BTreeMap<String, String> = BTreeMap::new();
        moves.insert("/S/ZONE.WAV".into(), "/new/zone.wav".into()); // also hits "/s/zone.wav" (first spelling kept above)
        moves.insert("/s/patch-chan.wav".into(), "/new/patch-chan.wav".into());
        moves.insert("/s/bus-head.wav".into(), "/new/bus-head.wav".into());
        moves.insert("/s/branch.wav".into(), "/new/branch.wav".into());
        moves.insert("/v/track.mp4".into(), "/new/track.mp4".into());
        moves.insert("/v/clip.mp4".into(), "/new/clip.mp4".into());
        moves.insert("/s/mix-standin.wav".into(), "/new/mix-standin.wav".into());
        moves.insert("d:/fx.wav".into(), "/new/fx.wav".into()); // both spellings of the fx path
        // the song before relinking: the clone `referenced_samples` walks must not have mutated it
        assert_eq!(lynx_core_j::video_player::read(song.channels[4].plugin_state.vec()).unwrap().path, "/v/clip.mp4");
        assert_eq!(apply_relocations(&mut song, &moves), 10); // both zone spellings, both fx spellings, and one each of the rest
        assert_eq!(song.channels[0].zones[0].path, "/new/zone.wav");
        assert_eq!(song.channels[0].zones[1].path, "/new/zone.wav");
        assert_eq!(song.channels[5].patcher.nodes[0].channel.sample_path, "/new/patch-chan.wav");
        assert_eq!(song.channels[5].patcher.nodes[0].channel.patcher.nodes[0].effect.sample_path, "/s/patch-fx.wav");
        assert_eq!(song.channels[5].patcher.nodes[0].bus_heads[0].head.as_ref().unwrap().sample_path, "/new/bus-head.wav");
        assert_eq!(song.video_tracks[0].clips[0].path, "/new/track.mp4");
        assert_eq!(song.mixer[0].stand_ins[0].path, "/new/mix-standin.wav");
        assert_eq!(song.mixer[0].effects[0].sample_path, "/new/fx.wav");
        assert_eq!(song.mixer[0].effects[0].branches[0].chain[0].sample_path, "/new/branch.wav");
        assert_eq!(song.mixer[0].effects[1].sample_path, "/new/fx.wav");
        // the Video Player's state was rewritten with the new path
        assert_eq!(lynx_core_j::video_player::read(song.channels[4].plugin_state.vec()).unwrap().path, "/new/clip.mp4");

        // C++ writes startMs before the pid parse can throw (parseSessionMarker)
        let mut marker = SessionMarker { start_ms: 7, pid: 9, ..Default::default() };
        assert!(!parse_session_marker("start=4242\n", &mut marker));
        assert_eq!((marker.start_ms, marker.pid, marker.process_start), (4242, 0, 0));
        // ... and an unparsable processStart fails after start and pid were written
        assert!(!parse_session_marker("start=1\npid=2\nprocessStart=x\n", &mut marker));
        assert_eq!((marker.start_ms, marker.pid), (1, 2));
    }

    // Rea134Tests.inc `rea134_unused_recordings` (the threaded-processing half is engine-side)
    #[test]
    fn rea134_unused_recordings() {
        assert!(same_path("C:\\Music\\a.wav", "c:/music/A.WAV"));
        assert!(!same_path("a.wav", "b.wav") && !same_path("a.wav", "a.wav2"));
        let recorded: Vec<String> = ["/p/Audio/Recorded/s_1.wav", "/p/Audio/Recorded/s_2.wav", "/p/Audio/Recorded/s_1.wav", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let unused = unused_recordings(&recorded, &["/p/Audio/Recorded/s_2.wav".into(), "/samples/kick.wav".into()]);
        assert_eq!(unused, vec!["/p/Audio/Recorded/s_1.wav".to_string()]);
        assert_eq!(unused_recordings(&recorded, &[]).len(), 2);
        // the audio clip a take became counts as a reference
        let mut song = Song::default();
        song.channels.edit().push(ChannelDef {
            instrument: InstrumentKind::AudioClip,
            sample_path: "/p/Audio/Recorded/s_1.wav".into(),
            ..Default::default()
        });
        let referenced = referenced_samples(&song);
        assert_eq!(unused_recordings(&recorded, &referenced), vec!["/p/Audio/Recorded/s_2.wav".to_string()]);
        // case/separator-insensitive dedupe: the same file spelled two ways is used once
        assert_eq!(unused_recordings(&["/P/Audio/Recorded/S_1.WAV".into(), "/p\\audio\\recorded\\s_1.wav".into()], &[]).len(), 1);
    }

    // Stab190rpTests.inc `stab190rp_session_markers_per_process` (pure half; the
    // MainComponent.cpp source-text checks stay with the UI port)
    #[test]
    fn stab190rp_session_markers_per_process() {
        assert_eq!(session_marker_text(1000, 41, 7), "start=1000\npid=41\nprocessStart=7\n");
        let (mut a, mut b, mut legacy, mut broken) = (SessionMarker::default(), SessionMarker::default(), SessionMarker::default(), SessionMarker::default());
        assert!(parse_session_marker(&session_marker_text(1000, 41, 7), &mut a));
        assert_eq!((a.start_ms, a.pid, a.process_start, a.legacy), (1000, 41, 7, false));
        assert!(parse_session_marker(&session_marker_text(2000, 42, 0), &mut b) && b.pid == 42);
        assert!(parse_session_marker("1795700000000\n", &mut legacy) && legacy.legacy && legacy.start_ms == 1795700000000);
        assert!(!parse_session_marker("nothing here", &mut broken));
        assert!(!parse_session_marker("", &mut broken));
        let alive = |pid: u32, _ps: u64| pid == 41; // (41 runs, 42 crashed)
        assert_eq!(newest_ended_session(&[a.clone(), b.clone()], Some(&alive)), 2000);
        assert_eq!(newest_ended_session(&[a.clone()], Some(&alive)), -1);
        assert_eq!(newest_ended_session(&[a, b, legacy], Some(&alive)), 1795700000000);
        assert_eq!(newest_ended_session(&[], Some(&alive)), -1);
        // no liveness oracle: every marker counts as ended (the enum default in the C++ walk)
        let mut c = SessionMarker::default();
        assert!(parse_session_marker(&session_marker_text(3000, 41, 7), &mut c));
        assert_eq!(newest_ended_session(&[c], None), 3000);
    }
}

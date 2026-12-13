//! The Versions panel: which saved versions and backups a project has, what a row says, the label file beside them,
//! "how long ago", the status line and the panel's geometry. Port of the JUCE-free logic of
//! `src/ui/VersionsPanel.cpp`; the list widget and the file dialog are host glue. The versions model is
//! `lynx_core_f::project_safety::versions`.

use crate::window_places::Rect;
use std::collections::BTreeMap;

// The versions model of `core/ProjectSafety.h` (its own module in the app; kept here because this crate only sees
// `lynx-core`).
pub mod versions {
    use super::BTreeMap;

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

    fn version_suffix(stem: &str) -> Option<usize> {
        let at = stem.rfind('_')?;
        let rest = &stem[at + 1..];
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) { Some(at) } else { None }
    }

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

    fn backup_kind(name: &str) -> Kind {
        if name.contains("(overwritten") { Kind::Overwritten } else { Kind::Autosaved }
    }

    fn is_backup_of(backup: &str, member: &str) -> bool {
        backup.starts_with(&format!("{member} ("))
    }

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
        let mut members: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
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
                    kind: backup_kind(&f.name),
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
        let mut s: String = text.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect();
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
            let Some((name, label)) = line.split_once('\t') else {
                continue;
            };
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
            (s / 86400).min(100_000) as i32
        }
    }
}
pub use versions::{Entry, FileInfo, Kind, Labels};

pub const PANEL_WIDTH: i32 = 620;
pub const PANEL_HEIGHT: i32 = 440;
pub const ROW_HEIGHT: i32 = 44;

/// What the panel is about: the open project (or only its stem) and the backup folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub project_file: Option<String>,
    pub project_stem: String,
    pub backup_folder: String,
    pub extension: String,
}

impl Context {
    /// The saved project's file but for its extension (or the stem of a never-saved one).
    pub fn current_stem(&self) -> String {
        match &self.project_file {
            Some(f) => strip_extension(f),
            None => self.project_stem.clone(),
        }
    }

    pub fn is_saved(&self) -> bool {
        self.project_file.is_some()
    }

    /// The folder the project is in.
    pub fn project_folder(&self) -> String {
        self.project_file.as_deref().map(folder_of).unwrap_or_default()
    }

    /// The family name of the labels file: the stem without its version number.
    pub fn family(&self) -> String {
        versions::family_of(&self.current_stem(), None)
    }

    pub fn labels_path(&self, backup: bool) -> String {
        let folder = if backup { &self.backup_folder } else { &self.project_folder() };
        format!("{}/{}", folder.trim_end_matches('/'), versions::labels_file_name(&self.family()))
    }
}

fn strip_extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(at) => name[..at].to_string(),
        None => name.to_string(),
    }
}

fn folder_of(path: &str) -> String {
    match path.rfind('/') {
        Some(at) => path[..at].to_string(),
        None => String::new(),
    }
}

/// A row's first line: what it is.
pub fn kind_text(e: &Entry) -> String {
    match e.kind {
        Kind::Version => format!("Version {}", e.number),
        Kind::Overwritten => "Before a save".to_string(),
        Kind::Autosaved => "Backup".to_string(),
    }
}

/// The entries of the panel: the project's versions (when saved) and its backups under the same family.
pub fn version_entries(c: &Context, project_files: &[FileInfo], backup_files: &[FileInfo], version_labels: &Labels, backup_labels: &Labels) -> Vec<Entry> {
    let saved = c.is_saved();
    let folder = c.project_folder();
    // a project opened from the backup folder itself: its neighbours are backups, not versions
    let own_folder = saved && folder != c.backup_folder;
    let no_labels = Labels::new();
    versions::list(
        if own_folder { project_files } else { &[] },
        backup_files,
        &c.current_stem(),
        own_folder,
        if own_folder { version_labels } else { &no_labels },
        backup_labels,
    )
}

/// The file a row points to.
pub fn version_file(c: &Context, e: &Entry) -> String {
    let folder = if e.kind == Kind::Version { c.project_folder() } else { c.backup_folder.clone() };
    format!("{}/{}{}", folder.trim_end_matches('/'), e.name, c.extension)
}

/// A label's new text: `Some(text)` writes it, `None` deletes the labels file (no labels left).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelWrite {
    pub path: String,
    pub text: Option<String>,
}

/// The cleanup: writes (or removes) the label of `entry` and drops the labels of files that are gone.
pub fn set_version_label(
    c: &Context,
    e: &Entry,
    label: &str,
    labels: &Labels,
    file_exists: impl Fn(&str) -> bool,
) -> LabelWrite {
    let backup = e.kind != Kind::Version;
    let folder = if backup { c.backup_folder.clone() } else { c.project_folder() };
    let mut labels = labels.clone();
    let clean = versions::clean_label(label);
    if clean.is_empty() {
        labels.remove(&e.name);
    } else {
        labels.insert(e.name.clone(), clean);
    }
    let labels = versions::pruned(&labels, Some(&|name: &str| file_exists(&format!("{}/{}{}", folder.trim_end_matches('/'), name, c.extension))));
    let text = versions::labels_to_text(&labels);
    LabelWrite { path: c.labels_path(backup), text: if text.is_empty() { None } else { Some(text) } }
}

/// "just now", "5 min ago", "3 h ago", "2 d ago".
pub fn version_ago(file_time_ms: i64, now_ms: i64) -> String {
    let mut unit = 0;
    let n = versions::ago_value((now_ms - file_time_ms) / 1000, &mut unit);
    match unit {
        0 => {
            if n < 1 {
                "just now".to_string()
            } else {
                format!("{} min ago", n)
            }
        }
        1 => format!("{} h ago", n),
        _ => format!("{} d ago", n),
    }
}

/// The status line: counts, the newest backup and whether the project was ever saved.
pub fn status_line(entries: &[Entry], saved: bool, now_ms: i64) -> String {
    let mut newest_backup = 0;
    let mut versions = 0;
    let mut backups = 0;
    for e in entries {
        if e.kind == Kind::Version {
            versions += 1;
        } else {
            backups += 1;
        }
        if e.kind == Kind::Autosaved {
            newest_backup = newest_backup.max(e.time);
        }
    }
    let mut line = format!("{} saved version(s), {} backup(s)", versions, backups);
    if newest_backup > 0 {
        line.push_str(&format!("  ·  Last backup: {}", version_ago(newest_backup, now_ms)));
    }
    if !saved {
        line.push_str("  ·  Not saved yet");
    }
    line
}

/// The panel's parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub title: Rect,
    pub status: Rect,
    pub list: Rect,
    pub open: Rect,
    pub show: Rect,
    pub label: Rect,
    pub new_version: Rect,
}

pub fn layout(bounds: Rect) -> Layout {
    let mut area = Rect::new(bounds.x + 12, bounds.y + 10, (bounds.w - 24).max(0), (bounds.h - 20).max(0));
    let title = Rect::new(area.x, area.y, area.w, 24);
    area.y += 24;
    area.h = (area.h - 24).max(0);
    let status = Rect::new(area.x, area.y, area.w, 20);
    area.y += 20 + 6;
    area.h = (area.h - 26).max(0);
    let buttons_y = area.y + area.h - 30;
    area.h = (area.h - 30 - 8).max(0);
    Layout {
        title,
        status,
        list: area,
        open: Rect::new(bounds.x + 12, buttons_y, 140, 30),
        show: Rect::new(bounds.x + 12 + 140 + 8, buttons_y, 124, 30),
        label: Rect::new(bounds.x + 12 + 140 + 8 + 124 + 8, buttons_y, 96, 30),
        new_version: Rect::new(bounds.x + bounds.w - 12 - 150, buttons_y, 150, 30),
    }
}

/// The row's columns: (left text right edge, date x, size x).
pub fn row_columns(width: i32) -> (i32, i32, i32) {
    const LEFT: i32 = 12;
    const DATE_WIDTH: i32 = 196;
    const SIZE_WIDTH: i32 = 74;
    (width - DATE_WIDTH - SIZE_WIDTH - 16 - LEFT, width - DATE_WIDTH - SIZE_WIDTH - 8, width - SIZE_WIDTH - 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            project_file: Some("/p/project/Song_3.lynx".into()),
            project_stem: "Song_3".into(),
            backup_folder: "/p/backup".into(),
            extension: ".lynx".into(),
        }
    }

    fn file(name: &str, time: i64, size: i64) -> FileInfo {
        FileInfo { name: name.into(), time, size }
    }

    fn project_files() -> Vec<FileInfo> {
        vec![file("Song", 1, 3), file("Song_2", 2, 7), file("Song_3", 3, 5), file("Other", 4, 5)]
    }

    fn backup_files() -> Vec<FileInfo> {
        vec![
            file("Song_3 (autosaved on 2026-10-20 at 14h19)", 5, 4),
            file("Song_2 (overwritten on 2026-10-20 at 13h00)", 4, 6),
            file("Else (autosaved on 2026-10-20 at 14h19)", 6, 7),
        ]
    }

    #[test]
    fn the_context_names_its_files() {
        let c = context();
        assert_eq!(c.current_stem(), "Song_3");
        assert!(c.is_saved());
        assert_eq!(c.project_folder(), "/p/project");
        assert_eq!(c.family(), "Song");
        assert_eq!(c.labels_path(false), "/p/project/Song.version-labels.txt");
        assert_eq!(c.labels_path(true), "/p/backup/Song.version-labels.txt");
        let fresh = Context { project_file: None, project_stem: "Else".into(), ..context() };
        assert_eq!(fresh.current_stem(), "Else");
        assert!(!fresh.is_saved());
        assert_eq!(fresh.project_folder(), "");
    }

    #[test]
    fn the_entries_are_the_projects_family() {
        let c = context();
        let entries = version_entries(&c, &project_files(), &backup_files(), &Labels::new(), &Labels::new());
        assert_eq!(entries.len(), 5); // Song, Song_2, Song_3 + 2 of the 3 backups
        let find = |name: &str| entries.iter().find(|e| e.name == name).unwrap();
        assert!(find("Song_3").current);
        assert!(!find("Song_2").current);
        assert_eq!(find("Song_2").size, 7);
        assert_eq!(version_file(&c, find("Song_2")), "/p/project/Song_2.lynx");
        assert_eq!(version_file(&c, find("Song_2 (overwritten on 2026-10-20 at 13h00)")), "/p/backup/Song_2 (overwritten on 2026-10-20 at 13h00).lynx");
        // a project opened from the backup folder lists only backups
        let from_backup = Context { project_file: Some("/p/backup/Song_3.lynx".into()), ..c.clone() };
        let only = version_entries(&from_backup, &project_files(), &backup_files(), &Labels::new(), &Labels::new());
        assert!(only.iter().all(|e| e.kind != Kind::Version));
        // a never-saved project lists just the backups filed under its name
        let fresh = Context { project_file: None, project_stem: "Else".into(), ..c.clone() };
        assert_eq!(version_entries(&fresh, &project_files(), &backup_files(), &Labels::new(), &Labels::new()).len(), 1);
    }

    #[test]
    fn labels_are_written_pruned_and_removed() {
        let c = context();
        let entries = version_entries(&c, &project_files(), &backup_files(), &Labels::new(), &Labels::new());
        let v2 = entries.iter().find(|e| e.name == "Song_2").unwrap();
        let exists = |path: &str| path.ends_with("Song_2.lynx") || path.ends_with("Song_3.lynx");
        let write = set_version_label(&c, v2, "  before the\tdrop ", &Labels::new(), exists);
        assert_eq!(write.path, "/p/project/Song.version-labels.txt");
        assert_eq!(write.text.as_deref(), Some("Song_2\tbefore the drop\n"));
        // an empty label removes it; with no labels left the file goes
        let labels = versions::labels_from_text(write.text.as_deref().unwrap());
        let remove = set_version_label(&c, v2, "", &labels, exists);
        assert_eq!(remove.text, None);
        // a label of a file that is gone is pruned on the next write
        let mut stale = Labels::new();
        stale.insert("Gone".into(), "x".into());
        stale.insert("Song_2".into(), "y".into());
        let pruned = set_version_label(&c, v2, "z", &stale, exists);
        assert_eq!(pruned.text, Some("Song_2\tz\n".to_string()));
    }

    #[test]
    fn a_rows_kind_and_how_long_ago() {
        let entries = version_entries(&context(), &project_files(), &backup_files(), &Labels::new(), &Labels::new());
        let v = entries.iter().find(|e| e.kind == Kind::Version).unwrap();
        assert!(kind_text(v).starts_with("Version "));
        assert_eq!(kind_text(&Entry { kind: Kind::Autosaved, ..Entry::default() }), "Backup");
        assert_eq!(kind_text(&Entry { kind: Kind::Overwritten, ..Entry::default() }), "Before a save");
        const MINUTE: i64 = 60_000;
        assert_eq!(version_ago(0, 30_000), "just now");
        assert_eq!(version_ago(0, 5 * MINUTE), "5 min ago");
        assert_eq!(version_ago(0, 3 * 60 * MINUTE), "3 h ago");
        assert_eq!(version_ago(0, 2 * 24 * 60 * MINUTE), "2 d ago");
    }

    #[test]
    fn the_status_line_counts_and_names_the_last_backup() {
        let entries = version_entries(&context(), &project_files(), &backup_files(), &Labels::new(), &Labels::new());
        let line = status_line(&entries, true, 10);
        assert!(line.starts_with("3 saved version(s), 2 backup(s)"));
        assert!(line.contains("Last backup:"));
        assert!(!line.contains("Not saved yet"));
        assert!(status_line(&[], false, 0).contains("Not saved yet"));
    }

    #[test]
    fn the_layout_has_its_buttons_under_the_list() {
        let l = layout(Rect::new(0, 0, PANEL_WIDTH, PANEL_HEIGHT));
        assert_eq!(l.title, Rect::new(12, 10, PANEL_WIDTH - 24, 24));
        assert_eq!(l.status.y, 34);
        assert_eq!(l.list.y, 60);
        assert!(l.list.y + l.list.h < l.open.y);
        assert!(l.open.x < l.show.x && l.show.x < l.label.x);
        assert_eq!(l.new_version.x + l.new_version.w, PANEL_WIDTH - 12);
        assert_eq!(l.open.y, l.new_version.y);
        let (text_right, date_x, size_x) = row_columns(PANEL_WIDTH);
        assert!(text_right < date_x && date_x < size_x);
        assert_eq!(size_x + 74 + 8, PANEL_WIDTH);
    }
}

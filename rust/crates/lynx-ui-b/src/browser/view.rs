//! Port of `src/core/BrowserView.cpp`: what a Browser shows (hidden roots, content filter, saved view), the file
//! type groups, folder-name hiding and merged root listings. Used by [`crate::browser`].

use std::collections::BTreeSet;

use lynx_core::samplefiles::{is_sample_extension, SAMPLE_FILE_EXTENSIONS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentFilter {
    #[default]
    All,
    Audio,
    Samples,
    Presets,
    Projects,
}

pub const CONTENT_FILTER_COUNT: usize = 5;

impl ContentFilter {
    pub const ALL: [ContentFilter; 5] =
        [ContentFilter::All, ContentFilter::Audio, ContentFilter::Samples, ContentFilter::Presets, ContentFilter::Projects];

    pub fn id(self) -> &'static str {
        match self {
            ContentFilter::Audio => "audio",
            ContentFilter::Samples => "samples",
            ContentFilter::Presets => "presets",
            ContentFilter::Projects => "projects",
            ContentFilter::All => "all",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentFilter::Audio => "Audio files only",
            ContentFilter::Samples => "Samples and SoundFonts",
            ContentFilter::Presets => "Presets",
            ContentFilter::Projects => "Projects and MIDI",
            ContentFilter::All => "All files",
        }
    }

    pub fn from_id(id: &str) -> ContentFilter {
        Self::ALL.into_iter().find(|f| f.id() == id).unwrap_or(ContentFilter::All)
    }
}

fn extension_of(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(dot) if dot + 1 < file_name.len() => file_name[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn is_font_ext(ext: &str) -> bool {
    matches!(ext, "sf2" | "sf3" | "dwp" | "dwb" | "gig" | "nki")
}

fn is_preset_ext(ext: &str) -> bool {
    ext == "fst"
}

fn is_project_ext(ext: &str) -> bool {
    matches!(ext, "lynx" | "flp" | "mid" | "midi")
}

/// Whether a file named `file_name` is listed under `filter`.
pub fn listed(file_name: &str, filter: ContentFilter) -> bool {
    let ext = extension_of(file_name);
    let audio = is_sample_extension(&ext);
    let font = is_font_ext(&ext);
    let preset = is_preset_ext(&ext);
    let project = is_project_ext(&ext);
    match filter {
        ContentFilter::Audio => audio,
        ContentFilter::Samples => audio || font,
        ContentFilter::Presets => preset || font,
        ContentFilter::Projects => project,
        ContentFilter::All => audio || font || preset || project,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    Project,
    PluginDatabase,
    FlSamples,
    FlDemos,
    FlMidi,
    FlPresets,
    PluginPresets,
    Speech,
    ClipboardFiles,
    Documents,
    Music,
    Desktop,
    Downloads,
    User,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub folders: Vec<String>,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergedEntry {
    pub name: String,
    pub from: i32,
    pub also: Vec<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergedListing {
    pub folders: Vec<MergedEntry>,
    pub files: Vec<MergedEntry>,
}

/// The union of the listings, names compared case-insensitively (ASCII).
pub fn merge_listings(listings: &[Listing]) -> MergedListing {
    let mut out = MergedListing::default();
    fn add(entries: &mut Vec<MergedEntry>, names: &[String], from: i32, merge: bool) {
        for name in names {
            let key = name.to_ascii_lowercase();
            if let Some(e) = entries.iter_mut().find(|e| e.name.to_ascii_lowercase() == key) {
                if merge && e.from != from && !e.also.contains(&from) {
                    e.also.push(from);
                }
            } else {
                entries.push(MergedEntry { name: name.clone(), from, also: Vec::new() });
            }
        }
    }
    for (i, l) in listings.iter().enumerate() {
        add(&mut out.folders, &l.folders, i as i32, true);
        add(&mut out.files, &l.files, i as i32, false);
    }
    out
}

pub const PROJECT_ROOT_ID: &str = "@project";
pub const PLUGINS_ROOT_ID: &str = "@plugins";

/// Whether a root is shown in the Sample browser before the user chose (only sample / audio places).
pub fn sample_browser_shows_by_default(kind: RootKind) -> bool {
    matches!(kind, RootKind::FlSamples | RootKind::Music | RootKind::Downloads | RootKind::User)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeGroup {
    pub name: &'static str,
    pub extensions: Vec<String>,
}

pub fn type_groups() -> Vec<TypeGroup> {
    vec![
        TypeGroup { name: "Audio", extensions: SAMPLE_FILE_EXTENSIONS.iter().map(|s| (*s).to_string()).collect() },
        TypeGroup { name: "MIDI", extensions: vec!["mid".into(), "midi".into()] },
        TypeGroup { name: "Projects", extensions: vec!["lynx".into(), "flp".into()] },
        TypeGroup { name: "Presets", extensions: vec!["fst".into()] },
        TypeGroup { name: "SoundFonts and instruments", extensions: vec!["sf2".into(), "sf3".into(), "dwp".into(), "dwb".into(), "gig".into(), "nki".into()] },
    ]
}

/// Whether `file_name` passes the user's types (none chosen = every type).
pub fn type_chosen(file_name: &str, types: &BTreeSet<String>) -> bool {
    types.is_empty() || types.contains(&extension_of(file_name))
}

fn glob_matches(text: &str, pattern: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let (mut ti, mut pi) = (0, 0);
    let mut star: Option<usize> = None;
    let mut mark = 0;
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// "Backup, old*,  .git" -> ["Backup", "old*", ".git"] (trimmed, empty ones and repeats dropped, ASCII case ignored).
pub fn parse_folder_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split(',') {
        let trimmed = part.trim_matches([' ', '\t']);
        let name: String = trimmed.chars().filter(|c| !matches!(c, '\n' | '\r' | '\t' | '/' | '\\')).collect();
        if name.is_empty() || name.chars().all(|c| c == '*') {
            continue;
        }
        if !out.iter().any(|o| o.to_ascii_lowercase() == name.to_ascii_lowercase()) {
            out.push(name);
        }
    }
    out
}

pub fn join_folder_names(names: &[String]) -> String {
    names.join(", ")
}

/// Whether a folder named `name` is hidden ('*' stands for any run of characters).
pub fn folder_name_hidden(name: &str, names: &[String]) -> bool {
    if names.is_empty() || name.is_empty() {
        return false;
    }
    let lowered = name.to_ascii_lowercase();
    names.iter().any(|n| glob_matches(&lowered, &n.to_ascii_lowercase()))
}

/// Whether a path goes through a hidden folder below `root`.
pub fn path_hidden(path: &str, root: &str, names: &[String]) -> bool {
    if names.is_empty() {
        return false;
    }
    let rest = if root.is_empty() {
        path
    } else if let Some(rest) = path.strip_prefix(root) {
        rest
    } else if path.get(..root.len()).is_some_and(|head| head.eq_ignore_ascii_case(root)) {
        // the ASCII case-insensitive prefix; `get` guarantees root.len() is a char boundary
        &path[root.len()..]
    } else {
        path
    };
    rest.split(['/', '\\']).filter(|p| !p.is_empty()).any(|p| folder_name_hidden(p, names))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub hidden: BTreeSet<String>,
    pub types: BTreeSet<String>,
    pub hidden_folder_names: Vec<String>,
    pub excluded: BTreeSet<String>,
    pub filter: ContentFilter,
    pub open: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl View {
    pub fn shows(&self, id: &str) -> bool {
        !self.hidden.contains(id)
    }

    pub fn set_shown(&mut self, id: &str, shown: bool) {
        if shown {
            self.hidden.remove(id);
        } else {
            self.hidden.insert(id.to_string());
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out += &format!("filter={}\n", self.filter.id());
        out += &format!("open={}\n", if self.open { 1 } else { 0 });
        out += &format!("bounds={},{},{},{}\n", self.x, self.y, self.width, self.height);
        for id in &self.hidden {
            out += &format!("hidden={id}\n");
        }
        for path in &self.excluded {
            out += &format!("excluded={path}\n");
        }
        for t in &self.types {
            out += &format!("type={t}\n");
        }
        for n in &self.hidden_folder_names {
            out += &format!("hideFolder={n}\n");
        }
        out
    }

    pub fn from_text(text: &str) -> View {
        let mut v = View::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            let Some(eq) = line.find('=') else { continue };
            let key = line[..eq].trim_matches([' ', '\t']);
            let value = line[eq + 1..].trim_matches([' ', '\t']);
            match key {
                "filter" => v.filter = ContentFilter::from_id(value),
                "open" => v.open = value == "1",
                "hidden" if !value.is_empty() => {
                    v.hidden.insert(value.to_string());
                }
                "excluded" if !value.is_empty() => {
                    v.excluded.insert(value.to_string());
                }
                "type" if !value.is_empty() => {
                    v.types.insert(value.to_ascii_lowercase());
                }
                "hideFolder" if !value.is_empty() => {
                    for n in parse_folder_names(value) {
                        if !v.hidden_folder_names.contains(&n) {
                            v.hidden_folder_names.push(n);
                        }
                    }
                }
                "bounds" => {
                    let n: Vec<i32> = value.split(',').map(|p| p.trim().parse().unwrap_or(0)).collect();
                    if n.len() == 4 && n[2] >= 0 && n[3] >= 0 {
                        (v.x, v.y, v.width, v.height) = (n[0], n[1], n[2], n[3]);
                    }
                }
                _ => {}
            }
        }
        v
    }
}

/// A view that hid one of a merged root's former ids keeps the merged root and leaves that folder out of it.
pub fn migrate_merged_root(view: &mut View, root_id: &str, former_ids: &[String]) -> bool {
    let mut changed = false;
    for id in former_ids {
        if id != root_id && view.hidden.remove(id) {
            view.excluded.insert(id.clone());
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/BrowserView163Tests.inc
    #[test]
    fn browser163_content_filter() {
        assert!(listed("Kick.WAV", ContentFilter::All));
        assert!(listed("pad.sf2", ContentFilter::All));
        assert!(!listed("readme.txt", ContentFilter::All));
        assert!(!listed("noextension", ContentFilter::All));
        assert!(listed("loop.flac", ContentFilter::Audio));
        assert!(!listed("pad.sf2", ContentFilter::Audio));
        assert!(listed("pad.SF3", ContentFilter::Samples));
        assert!(listed("hat.mp3", ContentFilter::Samples));
        assert!(!listed("beat.flp", ContentFilter::Samples));
        assert!(listed("lead.fst", ContentFilter::Presets));
        assert!(!listed("lead.wav", ContentFilter::Presets));
        assert!(listed("song.lynx", ContentFilter::Projects));
        assert!(listed("song.mid", ContentFilter::Projects));
        assert!(!listed("kick.wav", ContentFilter::Projects));
        for f in ContentFilter::ALL {
            assert_eq!(ContentFilter::from_id(f.id()), f);
        }
        assert_eq!(ContentFilter::from_id("bogus"), ContentFilter::All);
    }

    #[test]
    fn browser163_view_round_trip() {
        let mut v = View::default();
        assert!(v.shows("C:\\Users\\me\\Desktop"));
        v.set_shown("C:\\Users\\me\\Desktop", false);
        v.set_shown(PROJECT_ROOT_ID, false);
        v.filter = ContentFilter::Samples;
        v.open = true;
        (v.x, v.y, v.width, v.height) = (10, -20, 340, 600);
        assert!(!v.shows("C:\\Users\\me\\Desktop") && !v.shows(PROJECT_ROOT_ID) && v.shows(PLUGINS_ROOT_ID));
        assert_eq!(View::from_text(&v.to_text()), v);
        v.set_shown(PROJECT_ROOT_ID, true);
        assert!(v.shows(PROJECT_ROOT_ID));
        assert_eq!(View::from_text(""), View::default());
        assert_eq!(View::from_text("garbage\nfilter=presets\r\nbounds=1,2,x\n").filter, ContentFilter::Presets);
        assert!(sample_browser_shows_by_default(RootKind::FlSamples) && sample_browser_shows_by_default(RootKind::User));
        assert!(!sample_browser_shows_by_default(RootKind::Documents));
        assert!(!sample_browser_shows_by_default(RootKind::Project));
        assert!(!sample_browser_shows_by_default(RootKind::FlDemos));
        assert!(!sample_browser_shows_by_default(RootKind::PluginDatabase));
    }

    // tests/Browser190vhTests.inc
    #[test]
    fn browser190vh_lists_every_sample_extension_and_the_audio_group() {
        for e in SAMPLE_FILE_EXTENSIONS {
            let name = format!("x.{e}");
            assert!(listed(&name, ContentFilter::Audio));
            assert!(listed(&name, ContentFilter::Samples));
            assert!(listed(&name, ContentFilter::All));
            assert!(!listed(&name, ContentFilter::Projects));
            assert!(type_chosen(&name, &BTreeSet::from([e.to_string()])));
        }
        assert!(listed("Song.M4A", ContentFilter::Audio));
        assert!(listed("clip.aac", ContentFilter::Audio));
        assert!(!listed("notes.txt", ContentFilter::All));
        let source: BTreeSet<String> = SAMPLE_FILE_EXTENSIONS.iter().map(|s| s.to_string()).collect();
        let audio = type_groups().into_iter().find(|g| g.name == "Audio").unwrap();
        assert_eq!(audio.extensions.into_iter().collect::<BTreeSet<_>>(), source);
    }

    // tests/Issues178aTests.inc
    #[test]
    fn issues178a_merged_roots_keep_a_hidden_old_root_hidden() {
        let user = "C:/Users/u/Documents/Image-Line/FL Studio/Presets/Mixer presets";
        let data = "C:/Program Files/Image-Line/FL Studio 2026/Data/Patches/Mixer presets";

        let mut v = View::default(); // hid FL's copy: the root stays, FL's folder is left out
        v.set_shown(data, false);
        assert!(migrate_merged_root(&mut v, user, &[data.to_string()]));
        assert!(v.shows(user) && !v.hidden.contains(data) && v.excluded.contains(data));
        assert!(!migrate_merged_root(&mut v, user, &[data.to_string()])); // the next start: nothing more to do
        assert_eq!(View::from_text(&v.to_text()), v); // saved with the view

        let mut own = View::default(); // hid their own folder: the merged root stays hidden
        own.set_shown(user, false);
        assert!(!migrate_merged_root(&mut own, user, &[data.to_string()]));
        assert!(!own.shows(user) && own.excluded.is_empty());

        let mut untouched = View::default(); // nothing hidden: nothing changes
        assert!(!migrate_merged_root(&mut untouched, user, &[data.to_string()]) && untouched.hidden.is_empty());

        let mut alone = View::default(); // FL not installed: the root is the one folder there is
        alone.set_shown(data, false);
        assert!(!migrate_merged_root(&mut alone, data, &[]) && !alone.shows(data));
    }

    #[test]
    fn folder_name_hiding_and_merging() {
        let names = parse_folder_names("Backup, old*,  .git, backup, **");
        assert_eq!(names, vec!["Backup", "old*", ".git"]);
        assert_eq!(join_folder_names(&names), "Backup, old*, .git");
        assert!(folder_name_hidden("old stuff", &names));
        assert!(folder_name_hidden(".GIT", &names));
        assert!(!folder_name_hidden("Samples", &names));
        assert!(path_hidden("C:\\Samples\\old stuff\\kick.wav", "C:\\Samples", &names));
        assert!(!path_hidden("C:\\Samples\\drums\\kick.wav", "C:\\Samples", &names));
        // a root that is not a prefix, and a non-ASCII path: no byte slice inside a character
        assert!(!path_hidden("/tmp/é", "/tmp/x", &names));
        assert!(path_hidden("/tmp/é/old stuff/kick.wav", "/tmp/é", &names));
        assert!(!path_hidden("/tmp/é", "/tmp/é", &names));
        // ASCII case-insensitive roots still strip
        assert!(path_hidden("c:\\samples\\OLD STUFF\\kick.wav", "C:\\Samples", &names));
        assert!(!path_hidden("C:\\Samples\\drums\\kick.wav", "c:\\samples", &names));

        let listings = vec![
            Listing { folders: vec!["Scores".into(), "Mixer".into()], files: vec!["a.fst".into()] },
            Listing { folders: vec!["scores".into()], files: vec!["A.FST".into(), "b.fst".into()] },
        ];
        let merged = merge_listings(&listings);
        assert_eq!(merged.folders.len(), 2);
        assert_eq!(merged.folders[0].also, vec![1]);
        assert_eq!(merged.files.len(), 2);
        assert!(merged.files[0].also.is_empty());

        let mut v = View::default();
        v.set_shown("old-id", false);
        assert!(migrate_merged_root(&mut v, "new-id", &["old-id".into()]));
        assert!(v.excluded.contains("old-id") && !v.hidden.contains("old-id"));
        let types: BTreeSet<String> = ["wav".to_string()].into();
        assert!(type_chosen("Kick.WAV", &types) && !type_chosen("pad.sf2", &types));
        assert!(type_groups().iter().any(|g| g.name == "Audio" && g.extensions.contains(&"wav".to_string())));
    }
}

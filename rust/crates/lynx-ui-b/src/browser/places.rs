//! Port of `src/core/BrowserPlaces.h`: FL's six Browser tabs and the Live-style
//! sidebar groups/categories, as pure data/logic (no JUCE). Tests from
//! `tests/Browser190izTests.inc`.

use super::view::{ContentFilter, RootKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Tab {
    All = 0,
    Project = 1,
    Starred = 2,
    Plugins = 3,
    Presets = 4,
    Sounds = 5,
}

pub const TAB_COUNT: usize = 6;

/// The tabs left to right, as FL shows them.
pub const TAB_ORDER: [Tab; TAB_COUNT] = [
    Tab::All,
    Tab::Project,
    Tab::Plugins,
    Tab::Presets,
    Tab::Sounds,
    Tab::Starred,
];

pub fn slot_of(tab: Tab) -> i32 {
    TAB_ORDER.iter().position(|&t| t == tab).unwrap_or(0) as i32
}

/// FL's tab names (the tooltip / hint).
pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::All => "ALL",
        Tab::Project => "PROJECT",
        Tab::Plugins => "PLUGINS",
        Tab::Presets => "PRESETS",
        Tab::Sounds => "SOUNDS",
        Tab::Starred => "STARRED",
    }
}

/// Which folder places a tab lists (ALL: every one the view shows; PROJECT / PLUGINS / STARRED: none).
pub fn tab_shows_root(tab: Tab, kind: RootKind) -> bool {
    match tab {
        Tab::All => true,
        Tab::Presets => matches!(kind, RootKind::FlPresets | RootKind::PluginPresets),
        Tab::Sounds => matches!(
            kind,
            RootKind::FlSamples
                | RootKind::User
                | RootKind::Music
                | RootKind::Documents
                | RootKind::Desktop
                | RootKind::Downloads
                | RootKind::ClipboardFiles
        ),
        Tab::Project | Tab::Plugins | Tab::Starred => false,
    }
}

/// The content filter a tab lists its folders with: its own (PRESETS: presets, SOUNDS: audio), else the Browser's.
pub fn tab_filter(tab: Tab, browser_filter: ContentFilter) -> ContentFilter {
    match tab {
        Tab::Presets => ContentFilter::Presets,
        Tab::Sounds => ContentFilter::Audio,
        _ => browser_filter,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Collections,
    Library,
    Places,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    // Library
    All,
    Sounds,
    Drums,
    Instruments,
    AudioEffects,
    MidiEffects,
    Modulators,
    MaxForLive,
    PlugIns,
    Clips,
    Samples,
    Grooves,
    Tunings,
    Templates,
    // Places
    Packs,
    UserLibrary,
    CurrentProject,
    Folder,
    AddFolder,
    // Collections
    Collection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub group: Group,
    pub category: Category,
    pub label: String,
    pub available: bool,
    pub path: String,
    pub collection: i32,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            group: Group::Library,
            category: Category::All,
            label: String::new(),
            available: true,
            path: String::new(),
            collection: -1,
        }
    }
}

pub fn category_label(c: Category) -> &'static str {
    match c {
        Category::All => "All",
        Category::Sounds => "Sounds",
        Category::Drums => "Drums",
        Category::Instruments => "Instruments",
        Category::AudioEffects => "Audio Effects",
        Category::MidiEffects => "MIDI Effects",
        Category::Modulators => "Modulators",
        Category::MaxForLive => "Max for Live",
        Category::PlugIns => "Plug-Ins",
        Category::Clips => "Clips",
        Category::Samples => "Samples",
        Category::Grooves => "Grooves",
        Category::Tunings => "Tunings",
        Category::Templates => "Templates",
        Category::Packs => "Packs",
        Category::UserLibrary => "User Library",
        Category::CurrentProject => "Current Project",
        Category::Folder => "",
        Category::AddFolder => "Add Folder...",
        Category::Collection => "",
    }
}

pub const LIBRARY_ORDER: [Category; 14] = [
    Category::All,
    Category::Sounds,
    Category::Drums,
    Category::Instruments,
    Category::AudioEffects,
    Category::MidiEffects,
    Category::Modulators,
    Category::MaxForLive,
    Category::PlugIns,
    Category::Clips,
    Category::Samples,
    Category::Grooves,
    Category::Tunings,
    Category::Templates,
];

pub fn library_available(c: Category) -> bool {
    !matches!(c, Category::MaxForLive | Category::Grooves | Category::Tunings)
}

/// One folder place of the Browser (its roots, in their order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: String,
    pub kind: RootKind,
}

/// The sidebar's rows: Collections, Library, Places.
pub fn sidebar(collections: &[(i32, String)], places: &[Place]) -> Vec<Entry> {
    let mut out = Vec::new();
    for (number, name) in collections {
        out.push(Entry {
            group: Group::Collections,
            category: Category::Collection,
            collection: *number,
            label: name.clone(),
            ..Entry::default()
        });
    }
    for c in LIBRARY_ORDER {
        out.push(Entry {
            group: Group::Library,
            category: c,
            label: category_label(c).to_string(),
            available: library_available(c),
            ..Entry::default()
        });
    }
    let packs = places.iter().any(|p| p.kind == RootKind::FlSamples);
    let mut place = |category: Category, label: String, path: String| {
        out.push(Entry {
            group: Group::Places,
            category,
            label: if label.is_empty() { category_label(category).to_string() } else { label },
            path,
            ..Entry::default()
        });
    };
    if packs {
        place(Category::Packs, String::new(), String::new());
    }
    place(Category::UserLibrary, String::new(), String::new());
    place(Category::CurrentProject, String::new(), String::new());
    for p in places {
        if matches!(
            p.kind,
            RootKind::User
                | RootKind::Documents
                | RootKind::Music
                | RootKind::Desktop
                | RootKind::Downloads
                | RootKind::FlDemos
        ) {
            place(Category::Folder, p.name.clone(), p.path.clone());
        }
    }
    place(Category::AddFolder, String::new(), String::new());
    out
}

/// Which folder places a Library / Places entry lists (and under which content filter).
pub fn category_shows_root(c: Category, kind: RootKind) -> bool {
    match c {
        Category::All => true,
        Category::Sounds => matches!(kind, RootKind::FlPresets | RootKind::PluginPresets),
        Category::Drums | Category::Samples => matches!(
            kind,
            RootKind::FlSamples
                | RootKind::User
                | RootKind::Music
                | RootKind::Documents
                | RootKind::Desktop
                | RootKind::Downloads
                | RootKind::ClipboardFiles
        ),
        Category::Clips => matches!(kind, RootKind::FlMidi),
        Category::Packs => matches!(kind, RootKind::FlSamples),
        Category::UserLibrary => matches!(
            kind,
            RootKind::PluginPresets | RootKind::Speech | RootKind::ClipboardFiles
        ),
        _ => false,
    }
}

pub fn category_filter(c: Category, browser_filter: ContentFilter) -> ContentFilter {
    match c {
        Category::Sounds => ContentFilter::Presets,
        Category::Drums | Category::Samples => ContentFilter::Audio,
        Category::Clips => ContentFilter::Projects,
        _ => browser_filter,
    }
}

/// The Plugin database part an entry lists: -1 none, 0 effects, 1 generators, 2 both (All).
pub fn wants_plugins(c: Category) -> i32 {
    match c {
        Category::All => 2,
        Category::Instruments | Category::MidiEffects => 1,
        Category::AudioEffects => 0,
        Category::PlugIns | Category::Modulators => 2,
        _ => -1,
    }
}

/// Which Plugin database entries an entry keeps.
pub fn keeps_plugin(c: Category, generator: bool, group: &str, name: &str) -> bool {
    let contains = |word: &str| {
        let n = name.to_ascii_lowercase();
        n.contains(word)
    };
    match c {
        Category::All => true,
        Category::Instruments => generator && group != "VFX",
        Category::MidiEffects => generator && group == "VFX",
        Category::AudioEffects => !generator,
        Category::PlugIns => group.is_empty(),
        Category::Modulators => contains("controller") || contains("lfo") || contains("envelope follower"),
        _ => false,
    }
}

pub fn wants_project(c: Category) -> bool {
    matches!(c, Category::CurrentProject | Category::All)
}

/// Live's Drums: the words a drum sample's path is searched for.
pub fn drums_query() -> &'static str {
    "kick OR snare OR hat OR clap OR perc OR drum OR tom OR cymbal OR rim OR 808"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::view::{ContentFilter, RootKind};

    // tests/Browser190izTests.inc
    #[test]
    fn browser190iz_fl_six_tabs_in_fl_order() {
        // FL 2026: ALL, PROJECT, PLUGINS, PRESETS, SOUNDS, STARRED; the ids 0..2 stay what they were
        assert_eq!(Tab::All as i32, 0);
        assert_eq!(Tab::Project as i32, 1);
        assert_eq!(Tab::Starred as i32, 2);
        let names = ["ALL", "PROJECT", "PLUGINS", "PRESETS", "SOUNDS", "STARRED"];
        for i in 0..TAB_COUNT {
            assert_eq!(tab_name(TAB_ORDER[i]), names[i]);
            assert_eq!(slot_of(TAB_ORDER[i]), i as i32);
        }
        assert!(tab_shows_root(Tab::Presets, RootKind::FlPresets) && tab_shows_root(Tab::Presets, RootKind::PluginPresets));
        assert!(!tab_shows_root(Tab::Presets, RootKind::FlSamples));
        assert!(tab_shows_root(Tab::Sounds, RootKind::FlSamples) && tab_shows_root(Tab::Sounds, RootKind::User));
        assert!(!tab_shows_root(Tab::Sounds, RootKind::FlPresets) && !tab_shows_root(Tab::Sounds, RootKind::FlDemos));
        assert!(!tab_shows_root(Tab::Plugins, RootKind::User) && !tab_shows_root(Tab::Project, RootKind::User));
        assert!(tab_shows_root(Tab::All, RootKind::FlDemos));
        assert_eq!(tab_filter(Tab::Sounds, ContentFilter::All), ContentFilter::Audio);
        assert_eq!(tab_filter(Tab::Presets, ContentFilter::Audio), ContentFilter::Presets);
        assert_eq!(tab_filter(Tab::All, ContentFilter::Samples), ContentFilter::Samples);
    }

    #[test]
    fn browser190iz_live_sidebar_groups() {
        let rows = sidebar(
            &[(0, "Favorites".into()), (4, "Blue".into())],
            &[
                Place { name: "FL samples (Packs)".into(), path: "/fl/Packs".into(), kind: RootKind::FlSamples },
                Place { name: "Scores".into(), path: "/fl/Scores".into(), kind: RootKind::FlMidi },
                Place { name: "Music".into(), path: "/home/u/Music".into(), kind: RootKind::Music },
                Place { name: "My kits".into(), path: "/data/kits".into(), kind: RootKind::User },
            ],
        );
        // Collections first, then Live's 14 Library entries, then Places
        assert_eq!(rows.len(), 2 + 14 + 6);
        assert!(rows[0].group == Group::Collections && rows[0].collection == 0 && rows[0].label == "Favorites");
        assert_eq!(rows[1].collection, 4);
        assert!(rows[2].group == Group::Library && rows[2].label == "All");
        assert!(rows[2 + 7].label == "Max for Live" && !rows[2 + 7].available);
        assert!(rows[2 + 11].label == "Grooves" && !rows[2 + 11].available);
        assert!(rows[2 + 13].label == "Templates" && rows[2 + 13].available);
        let places = &rows[16..];
        assert_eq!(places[0].category, Category::Packs);
        assert_eq!(places[1].category, Category::UserLibrary);
        assert!(places[2].category == Category::CurrentProject && places[2].label == "Current Project");
        assert!(places[3].category == Category::Folder && places[3].label == "Music" && places[3].path == "/home/u/Music");
        assert_eq!(places[4].label, "My kits");
        assert_eq!(places[5].category, Category::AddFolder);
        // no FL packs: no Packs place
        let empty: Vec<(i32, String)> = vec![];
        let no_places: Vec<Place> = vec![];
        assert_eq!(sidebar(&empty, &no_places).first().unwrap().category, Category::All);
        assert_eq!(sidebar(&empty, &no_places)[14].category, Category::UserLibrary);
    }

    #[test]
    fn browser190iz_live_categories_list_the_right_places() {
        assert!(category_shows_root(Category::Samples, RootKind::FlSamples) && category_shows_root(Category::Samples, RootKind::User));
        assert!(!category_shows_root(Category::Samples, RootKind::FlPresets));
        assert!(category_shows_root(Category::Sounds, RootKind::PluginPresets) && !category_shows_root(Category::Sounds, RootKind::Music));
        assert!(category_shows_root(Category::Clips, RootKind::FlMidi) && !category_shows_root(Category::Clips, RootKind::FlSamples));
        assert!(category_shows_root(Category::Packs, RootKind::FlSamples) && !category_shows_root(Category::Packs, RootKind::User));
        assert_eq!(category_filter(Category::Samples, ContentFilter::All), ContentFilter::Audio);
        assert_eq!(category_filter(Category::Clips, ContentFilter::All), ContentFilter::Projects);
        assert_eq!(category_filter(Category::Packs, ContentFilter::Samples), ContentFilter::Samples);
        assert!(wants_plugins(Category::Instruments) == 1 && wants_plugins(Category::AudioEffects) == 0 && wants_plugins(Category::Samples) == -1);
        assert!(keeps_plugin(Category::Instruments, true, "LYNX", "Synth") && !keeps_plugin(Category::Instruments, true, "VFX", "VFX Arp"));
        assert!(keeps_plugin(Category::MidiEffects, true, "VFX", "VFX Arp") && !keeps_plugin(Category::MidiEffects, false, "", "EQ"));
        assert!(keeps_plugin(Category::AudioEffects, false, "LYNX", "Facet EQ") && !keeps_plugin(Category::AudioEffects, true, "LYNX", "Synth"));
        assert!(keeps_plugin(Category::PlugIns, false, "", "Vital") && !keeps_plugin(Category::PlugIns, false, "LYNX", "Facet EQ"));
        assert!(keeps_plugin(Category::Modulators, false, "FL engines", "Fruity Peak Controller"));
        assert!(!keeps_plugin(Category::Modulators, false, "FL engines", "Fruity Delay"));
        assert!(wants_project(Category::CurrentProject) && !wants_project(Category::Samples));
    }
}

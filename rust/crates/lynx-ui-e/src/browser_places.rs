//! Port of `src/core/BrowserPlaces.h`: FL 2026's six Browser tabs and the Clip-launch layout's Live-style
//! sidebar (Collections / Library / Places). Used by `src/ui/BrowserTagsLive.inc`; the tab icons and the
//! sidebar drawing stay the host. The folder kinds and content filters are `lynx-ui-b`'s
//! [`browser::view`](lynx_ui_b::browser::view), which ports `core/BrowserView.h`.

use lynx_ui_b::browser::view::{ContentFilter, RootKind};

// --- FL's tabs -------------------------------------------------------------------------------
/// The tab ids keep the Browser's earlier numbers (0 ALL, 1 PROJECT, 2 STARRED).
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
pub const TAB_ORDER: [Tab; TAB_COUNT] = [Tab::All, Tab::Project, Tab::Plugins, Tab::Presets, Tab::Sounds, Tab::Starred];

impl Tab {
    pub fn id(self) -> i32 {
        self as i32
    }
}

pub fn slot_of(tab: Tab) -> i32 {
    TAB_ORDER.iter().position(|&t| t == tab).unwrap_or(0) as i32
}

/// FL's tab names (the tooltip / hint; the tab itself shows only its icon).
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

/// The content filter a tab lists its folders with: its own (PRESETS: presets, SOUNDS: audio), else the
/// Browser's.
pub fn tab_filter(tab: Tab, browser_filter: ContentFilter) -> ContentFilter {
    match tab {
        Tab::Presets => ContentFilter::Presets,
        Tab::Sounds => ContentFilter::Audio,
        _ => browser_filter,
    }
}

// --- Live's sidebar --------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Collections,
    Library,
    Places,
}

/// The sidebar's Library entries in Live's order, and the places LYNX adds.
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
    /// English (the UI translates it; a folder's / collection's own name as it is).
    pub label: String,
    /// False: dimmed, can't be picked.
    pub available: bool,
    /// `Category::Folder`.
    pub path: String,
    /// `Category::Collection`.
    pub collection: i32,
}

impl Default for Entry {
    fn default() -> Entry {
        Entry {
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

fn place_entry(c: Category, label: &str, path: &str) -> Entry {
    Entry {
        group: Group::Places,
        category: c,
        label: if label.is_empty() { category_label(c).to_string() } else { label.to_string() },
        available: true,
        path: path.to_string(),
        collection: -1,
    }
}

/// The sidebar's rows: Collections (the shown collections: `collections` = their numbers and names),
/// Library, Places (Packs when FL's packs are there, User Library, Current Project, the user's own
/// folders and the system folders the Browser shows, Add Folder...).
pub fn sidebar(collections: &[(i32, String)], places: &[Place]) -> Vec<Entry> {
    let mut out = Vec::new();
    for (number, name) in collections {
        out.push(Entry {
            group: Group::Collections,
            category: Category::Collection,
            label: name.clone(),
            available: true,
            path: String::new(),
            collection: *number,
        });
    }
    for &c in &LIBRARY_ORDER {
        out.push(Entry {
            group: Group::Library,
            category: c,
            label: category_label(c).to_string(),
            available: library_available(c),
            path: String::new(),
            collection: -1,
        });
    }
    let packs = places.iter().any(|p| p.kind == RootKind::FlSamples);
    if packs {
        out.push(place_entry(Category::Packs, "", ""));
    }
    out.push(place_entry(Category::UserLibrary, "", ""));
    out.push(place_entry(Category::CurrentProject, "", ""));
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
            out.push(place_entry(Category::Folder, &p.name, &p.path));
        }
    }
    out.push(place_entry(Category::AddFolder, "", ""));
    out
}

/// Which folder places a Library / Places entry lists (the Plugin database and the project are
/// separate: `wants_plugins` / `wants_project`).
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
        Category::Clips => kind == RootKind::FlMidi,
        Category::Packs => kind == RootKind::FlSamples,
        Category::UserLibrary => {
            matches!(kind, RootKind::PluginPresets | RootKind::Speech | RootKind::ClipboardFiles)
        }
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

/// Which Plugin database entries an entry keeps (`group`: the entry's format group, "LYNX", "FL
/// engines", "VFX", "" = installed; `name`: its name).
pub fn keeps_plugin(c: Category, generator: bool, group: &str, name: &str) -> bool {
    let contains = |word: &str| name.to_ascii_lowercase().contains(word);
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

/// Live's Drums: the words a drum sample's path is searched for (OR between them).
pub fn drums_query() -> &'static str {
    "kick OR snare OR hat OR clap OR perc OR drum OR tom OR cymbal OR rim OR 808"
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Browser190izTests.inc
    #[test]
    fn browser190iz_fl_six_tabs_in_fl_order() {
        assert_eq!((Tab::All.id(), Tab::Project.id(), Tab::Starred.id()), (0, 1, 2));
        let expected = ["ALL", "PROJECT", "PLUGINS", "PRESETS", "SOUNDS", "STARRED"];
        for (i, tab) in TAB_ORDER.iter().enumerate() {
            assert_eq!(tab_name(*tab), expected[i]);
            assert_eq!(slot_of(*tab), i as i32);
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

    fn place(name: &str, path: &str, kind: RootKind) -> Place {
        Place { name: name.into(), path: path.into(), kind }
    }

    #[test]
    fn browser190iz_live_sidebar_groups() {
        let rows = sidebar(
            &[(0, "Favorites".into()), (4, "Blue".into())],
            &[
                place("FL samples (Packs)", "/fl/Packs", RootKind::FlSamples),
                place("Scores", "/fl/Scores", RootKind::FlMidi),
                place("Music", "/home/u/Music", RootKind::Music),
                place("My kits", "/data/kits", RootKind::User),
            ],
        );
        assert_eq!(rows.len(), 2 + 14 + 6);
        assert_eq!((rows[0].group, rows[0].collection, rows[0].label.as_str()), (Group::Collections, 0, "Favorites"));
        assert_eq!(rows[1].collection, 4);
        assert_eq!((rows[2].group, rows[2].label.as_str()), (Group::Library, "All"));
        assert_eq!((rows[2 + 7].label.as_str(), rows[2 + 7].available), ("Max for Live", false));
        assert_eq!((rows[2 + 11].label.as_str(), rows[2 + 11].available), ("Grooves", false));
        assert_eq!((rows[2 + 13].label.as_str(), rows[2 + 13].available), ("Templates", true));
        let places = &rows[16..];
        assert_eq!(places[0].category, Category::Packs);
        assert_eq!(places[1].category, Category::UserLibrary);
        assert_eq!((places[2].category, places[2].label.as_str()), (Category::CurrentProject, "Current Project"));
        assert_eq!(
            (places[3].category, places[3].label.as_str(), places[3].path.as_str()),
            (Category::Folder, "Music", "/home/u/Music")
        );
        assert_eq!(places[4].label, "My kits");
        assert_eq!(places[5].category, Category::AddFolder);
        assert_eq!(sidebar(&[], &[])[0].category, Category::All);
        assert_eq!(sidebar(&[], &[])[14].category, Category::UserLibrary);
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
        assert_eq!(
            (wants_plugins(Category::Instruments), wants_plugins(Category::AudioEffects), wants_plugins(Category::Samples)),
            (1, 0, -1)
        );
        assert!(keeps_plugin(Category::Instruments, true, "LYNX", "Synth"));
        assert!(!keeps_plugin(Category::Instruments, true, "VFX", "VFX Arp"));
        assert!(keeps_plugin(Category::MidiEffects, true, "VFX", "VFX Arp") && !keeps_plugin(Category::MidiEffects, false, "", "EQ"));
        assert!(keeps_plugin(Category::AudioEffects, false, "LYNX", "Facet EQ") && !keeps_plugin(Category::AudioEffects, true, "LYNX", "Synth"));
        assert!(keeps_plugin(Category::PlugIns, false, "", "Vital") && !keeps_plugin(Category::PlugIns, false, "LYNX", "Facet EQ"));
        assert!(keeps_plugin(Category::Modulators, false, "FL engines", "Fruity Peak Controller"));
        assert!(!keeps_plugin(Category::Modulators, false, "FL engines", "Fruity Delay"));
        assert!(wants_project(Category::CurrentProject) && !wants_project(Category::Samples));
    }
}

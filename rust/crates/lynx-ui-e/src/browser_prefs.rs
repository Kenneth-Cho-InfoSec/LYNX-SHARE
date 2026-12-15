//! Port of the prefs half of `src/ui/BrowserComponent.cpp`: `prefsFile` / `loadPrefs` /
//! `savePrefs` — the Browser's `browser-prefs.txt` (and the sample browser's
//! `browser-prefs-samples.txt`) text: the tab, the tags panel and its picked tags, the Live
//! entry, the Loop Browser's panel / categories / layout and whether Recent downloads is open.
//! The file itself, the engine's full-sample-preview switch and the tag store stay in the host:
//! `full_sample_preview` comes back as the value to apply (the main Browser only), the engine's
//! current value is handed to [`Prefs::to_text`], and whether a picked tag still shows is asked
//! of the shown-tags store.

use crate::browser_places::{library_available, Category, Entry, TAB_COUNT};
use crate::browser_tags::Match;
use crate::loop_keywords::Layout;

/// The Browser's role (`BrowserComponent::Role`): the main Browser or the separate sample
/// browser window. `fullSamplePreview` is read only for the main one, `loopsPanel` only for
/// the sample one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Samples,
}

/// `prefsFile()`: the settings file's name for this Browser's role.
pub fn prefs_file_name(role: Role) -> &'static str {
    match role {
        Role::Main => "browser-prefs.txt",
        Role::Samples => "browser-prefs-samples.txt",
    }
}

/// `browserplaces::Category` by its enum value (the prefs file's `liveCategory`): the order of
/// `BrowserPlaces.h`'s enum, `collection` last.
const CATEGORY_BY_ID: [Category; 20] = [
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
    Category::Packs,
    Category::UserLibrary,
    Category::CurrentProject,
    Category::Folder,
    Category::AddFolder,
    Category::Collection,
];

/// A Live category's enum value.
pub fn category_id(c: Category) -> i32 {
    CATEGORY_BY_ID.iter().position(|&x| x == c).unwrap_or(0) as i32
}

/// The category of an enum value already clamped to `0..=collection`.
fn category_of_id(id: i32) -> Category {
    CATEGORY_BY_ID[id.clamp(0, 19) as usize]
}

/// `juce::jlimit`: clamp into `[lo, hi]`.
fn jlimit(lo: i32, hi: i32, v: i32) -> i32 {
    v.clamp(lo, hi)
}

/// `juce::String::getIntValue()`: the leading signed integer (0 when there is none).
fn int_value(s: &str) -> i32 {
    let s = s.trim_start();
    let (sign, digits) = match s.strip_prefix('-') {
        Some(r) => (-1i64, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let taken: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if taken.is_empty() {
        0
    } else {
        (sign * taken.parse::<i64>().unwrap_or(0)).clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }
}

/// The Browser's saved prefs (`loadPrefs` / `savePrefs`), with their member defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// `tab` (clamped to `0..tabCount-1` on load).
    pub tab: i32,
    /// `fullSamplePreview`: the value the file asks the engine for — `Some` only when the main
    /// Browser read it (the sample browser never touches the engine's switch).
    pub full_sample_preview: Option<bool>,
    /// `tagsPanel`.
    pub tags_panel_shown: bool,
    /// `tagMatch` (`all` only when the value is exactly `"all"`).
    pub match_mode: Match,
    /// The `tag=` lines, in order (duplicates kept, as `push_back` kept them).
    pub picked: Vec<String>,
    /// The Live entry being shown (`liveCategory` / `liveCollection` / `livePath`).
    pub live_selection: Entry,
    /// `loopsPanel` (read only for the sample browser).
    pub loops_shown: bool,
    /// `loopCategories` (clamped to `1..7` on load).
    pub loop_category_mask: i32,
    /// `loopLayout` (the `|`-joined layout text).
    pub loop_layout: Layout,
    /// `recentDownloads`: Recent downloads is open.
    pub downloads_open: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            tab: 0,
            full_sample_preview: None,
            tags_panel_shown: false,
            match_mode: Match::Any,
            picked: Vec::new(),
            live_selection: Entry::default(),
            loops_shown: false,
            loop_category_mask: 1,
            loop_layout: Layout::defaults(),
            downloads_open: false,
        }
    }
}

impl Prefs {
    /// `loadPrefs` over the prefs file's text (`read_prefs` false: nothing is read, the
    /// defaults stand). `tag_shown` is `shownTags().exists(t)` after the lines are read.
    pub fn load(text: &str, role: Role, read_prefs: bool, tag_shown: impl Fn(&str) -> bool) -> Prefs {
        if !read_prefs {
            return Prefs::default();
        }
        let mut p = Prefs::default();
        for line in text.lines() {
            // key = upToFirstOccurrenceOf ("=", ...).trim(); value = fromFirstOccurrenceOf ("=", ...).trim()
            let (raw_key, raw_value) = match line.split_once('=') {
                Some((k, v)) => (k, v),
                None => (line, ""),
            };
            let key = raw_key.trim();
            let value = raw_value.trim();
            match key {
                "tab" => p.tab = jlimit(0, TAB_COUNT as i32 - 1, int_value(value)),
                "fullSamplePreview" => {
                    if role == Role::Main {
                        p.full_sample_preview = Some(value == "1");
                    }
                }
                "tagsPanel" => p.tags_panel_shown = value == "1",
                "tagMatch" => p.match_mode = if value == "all" { Match::All } else { Match::Any },
                "tag" => {
                    if !value.is_empty() {
                        p.picked.push(value.to_string());
                    }
                }
                "liveCategory" => {
                    p.live_selection.category = category_of_id(jlimit(0, category_id(Category::Collection), int_value(value)));
                }
                "liveCollection" => p.live_selection.collection = int_value(value),
                "livePath" => p.live_selection.path = value.to_string(),
                // the Loop Browser is the sample browser's; the main Browser never shows it
                "loopsPanel" => p.loops_shown = value == "1" && role == Role::Samples,
                "loopCategories" => p.loop_category_mask = jlimit(1, 7, int_value(value)),
                "loopLayout" => p.loop_layout = Layout::from_text(&value.replace('|', "\n")),
                "recentDownloads" => p.downloads_open = value == "1",
                _ => {}
            }
        }
        // picked tags the shown store no longer has stop filtering
        p.picked.retain(|t| tag_shown(t));
        if !library_available(p.live_selection.category) || p.live_selection.category == Category::AddFolder {
            p.live_selection = Entry::default();
        }
        p
    }

    /// `savePrefs`: the text to write (`None` when `--shots` leaves the user's file alone).
    /// `full_sample_preview` is the engine's current switch, written for either role.
    pub fn to_text(&self, full_sample_preview: bool, read_prefs: bool) -> Option<String> {
        if !read_prefs {
            return None;
        }
        let mut text = String::new();
        text.push_str(&format!("tab={}\n", self.tab));
        text.push_str(&format!("fullSamplePreview={}\n", full_sample_preview as i32));
        text.push_str(&format!("tagsPanel={}\n", self.tags_panel_shown as i32));
        text.push_str(&format!("tagMatch={}\n", if self.match_mode == Match::All { "all" } else { "any" }));
        text.push_str(&format!("liveCategory={}\n", category_id(self.live_selection.category)));
        text.push_str(&format!("liveCollection={}\n", self.live_selection.collection));
        text.push_str(&format!("livePath={}\n", self.live_selection.path));
        text.push_str(&format!("loopsPanel={}\n", self.loops_shown as i32));
        text.push_str(&format!("loopCategories={}\n", self.loop_category_mask));
        text.push_str(&format!("recentDownloads={}\n", self.downloads_open as i32));
        if self.loop_layout != Layout::defaults() {
            // trimEnd, then the newlines become the line's `|` separators
            text.push_str(&format!(
                "loopLayout={}\n",
                self.loop_layout.to_text().trim_end().replace('\n', "|")
            ));
        }
        for t in &self.picked {
            text.push_str(&format!("tag={t}\n"));
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loop_keywords::Category as LoopCategory;

    fn all_shown(_: &str) -> bool {
        true
    }

    // BrowserComponent::loadPrefs / savePrefs (syslog-free edges: clamps, role gates, pruning)
    #[test]
    fn browser_prefs_round_trip_and_exact_text() {
        let mut layout = Layout::defaults();
        assert!(layout.swap(LoopCategory::Instrument, 0, 1));
        let mut p = Prefs {
            tab: 4,
            tags_panel_shown: true,
            match_mode: Match::All,
            picked: vec!["deep".into(), "warm/pad".into()],
            live_selection: Entry {
                category: Category::Collection,
                collection: 2,
                path: "/music".into(),
                ..Entry::default()
            },
            loops_shown: true,
            loop_category_mask: 5,
            loop_layout: layout,
            downloads_open: true,
            ..Prefs::default()
        };
        let text = p.to_text(true, true).unwrap();
        let order: Vec<&str> = text.lines().map(|l| l.split('=').next().unwrap()).collect();
        assert_eq!(
            order,
            [
                "tab", "fullSamplePreview", "tagsPanel", "tagMatch", "liveCategory", "liveCollection", "livePath",
                "loopsPanel", "loopCategories", "recentDownloads", "loopLayout", "tag", "tag",
            ]
        );
        assert!(text.starts_with("tab=4\nfullSamplePreview=1\ntagsPanel=1\ntagMatch=all\nliveCategory=19\n"));
        let layout_line = text.lines().find(|l| l.starts_with("loopLayout=")).unwrap();
        assert!(layout_line.starts_with("loopLayout=instrument=") && layout_line.contains('|'));
        let back = Prefs::load(&text, Role::Samples, true, all_shown);
        p.full_sample_preview = None; // the sample browser does not read the engine's switch
        assert_eq!(back, p);
        let back_main = Prefs::load(&text, Role::Main, true, all_shown);
        assert_eq!(back_main.full_sample_preview, Some(true));
        assert!(!back_main.loops_shown); // loopsPanel is read only for the sample browser
    }

    #[test]
    fn browser_prefs_default_layout_writes_no_loop_layout_line() {
        let text = Prefs::default().to_text(false, true).unwrap();
        assert_eq!(
            text,
            "tab=0\nfullSamplePreview=0\ntagsPanel=0\ntagMatch=any\nliveCategory=0\nliveCollection=-1\nlivePath=\n\
             loopsPanel=0\nloopCategories=1\nrecentDownloads=0\n"
        );
        assert_eq!(Prefs::load(&text, Role::Main, true, all_shown).full_sample_preview, Some(false));
        // --shots leave the user's file alone, both ways
        assert_eq!(Prefs::load("tab=3\n", Role::Main, false, all_shown), Prefs::default());
        assert_eq!(Prefs::default().to_text(true, false), None);
    }

    #[test]
    fn browser_prefs_clamps_and_parses_like_juce() {
        let p = Prefs::load(
            " tab = 99 \nloopCategories=0\nliveCategory=-4\nliveCollection=3x\nunknown=1\nnoequals\ntag=\ntag= warm \ntag=warm\n",
            Role::Main,
            true,
            all_shown,
        );
        assert_eq!(p.tab, 5); // tabCount - 1
        assert_eq!(p.loop_category_mask, 1);
        assert_eq!(p.live_selection.category, Category::All);
        assert_eq!(p.live_selection.collection, 3); // getIntValue stops at the non-digit
        assert_eq!(p.picked, ["warm", "warm"]); // trimmed, empties skipped, duplicates kept
        let p = Prefs::load("tab=-2\nloopCategories=42\nliveCategory=99\n", Role::Main, true, all_shown);
        assert_eq!(p.tab, 0);
        assert_eq!(p.loop_category_mask, 7);
        // 99 clamps to `collection`, which is available, so the entry stands
        assert_eq!(p.live_selection.category, Category::Collection);
    }

    #[test]
    fn browser_prefs_prunes_picked_and_resets_an_unavailable_live_entry() {
        let p = Prefs::load(
            "tag=kept\ntag=gone\ntagMatch=ALL\nliveCategory=7\nliveCollection=4\nlivePath=/x\n",
            Role::Main,
            true,
            |t| t == "kept",
        );
        assert_eq!(p.picked, ["kept"]);
        assert_eq!(p.match_mode, Match::Any); // only exactly "all" matches all
        assert_eq!(p.live_selection, Entry::default()); // MaxForLive is dimmed: not a saved place
        // AddFolder (18, "Add Folder...") resets the same way
        let p = Prefs::load("liveCategory=18\n", Role::Main, true, all_shown);
        assert_eq!(p.live_selection, Entry::default());
        // but a Folder entry keeps its path and stays
        let p = Prefs::load("liveCategory=17\nlivePath=/samples\n", Role::Main, true, all_shown);
        assert_eq!(p.live_selection.category, Category::Folder);
        assert_eq!(p.live_selection.path, "/samples");
    }

    #[test]
    fn browser_prefs_file_names_and_role_gates() {
        assert_eq!(prefs_file_name(Role::Main), "browser-prefs.txt");
        assert_eq!(prefs_file_name(Role::Samples), "browser-prefs-samples.txt");
        let text = "fullSamplePreview=1\nloopsPanel=1\n";
        let main = Prefs::load(text, Role::Main, true, all_shown);
        assert_eq!(main.full_sample_preview, Some(true));
        assert!(!main.loops_shown);
        let samples = Prefs::load(text, Role::Samples, true, all_shown);
        assert_eq!(samples.full_sample_preview, None);
        assert!(samples.loops_shown);
    }
}

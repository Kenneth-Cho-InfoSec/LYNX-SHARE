//! The Settings options index for the command palette: every caption of every Settings page,
//! with its page, its section and the English words it carries. Port of the pure parts of
//! `src/ui/SettingsDialog.cpp` (`collectOptions`, `indexSettingsPanel`, `loadIndex`, `saveIndex`
//! and the cache rules of `settingsOptions`); walking live JUCE components and reading the pages
//! off screen is host glue. The C++ selftest is `runOptionsux190qxSelftest` §2 in
//! `src/Optionsux190qx.inc` (there are at least 150 options, at least two on each of MIDI, Audio,
//! General, Files, Theme, Project, Info and Extras, and the Settings search finds each one).
//!
//! It also ports the command-palette rows built from the index in `MainComponent::commandPaletteItems`
//! (§4 the Settings pages, §4b every option) and what running one does (`openSettings`'s page clamp and
//! `SettingsPanel::reveal` / `revealInSettings`), as data plus a small host trait; opening the window
//! and outlining the control stay host glue.

use crate::settings::{FindModel, FindNode, SettingsPage};
use crate::settings_panel::SettingsPanelModel;
use lynx_platform::action_search::{Entry, Kind};

/// The index file in the settings folder (`settings-index.txt`).
pub const INDEX_FILE: &str = "settings-index.txt";
/// A candidate caption is listed only when longer than this, after trimming.
pub const MIN_TEXT_LENGTH: usize = 2;
/// A row caption longer than this is a note under a control, not a caption.
pub const MAX_CAPTION_LENGTH: usize = 64;

/// One indexed Settings option (`SettingsOption` in `SettingsDialog.h`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsOption {
    pub page: SettingsPage,
    pub text: String,
    pub section: String,
    /// the search words the control carries (`lynxSearchText`); empty in the page's language
    pub english: String,
}

// --- the component tree the collector walks ----------------------------------------------------

/// What a node is, for the collector: a section title, a button, a label, one of the editors the
/// collector never lists (`TextEditor` / `ComboBox` / `ListBox`), or anything else (a container,
/// whose children are visited).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexNodeKind {
    Container,
    SectionTitle(String),
    Button(String),
    Label { text: String, editable: bool },
    EditorLike,
}

/// A stand-in for a component of a Settings page: its top within the page (`y`, already in page
/// coordinates), whether it shows, and its children in layout order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexNode {
    pub y: i32,
    pub visible: bool,
    /// the `lynxSearchText` property, when it is a string
    pub search_text: Option<String>,
    pub kind: IndexNodeKind,
    pub children: Vec<IndexNode>,
}

impl IndexNode {
    pub fn container(y: i32, visible: bool, children: Vec<IndexNode>) -> Self {
        IndexNode { y, visible, search_text: None, kind: IndexNodeKind::Container, children }
    }

    pub fn section_title(y: i32, visible: bool, text: &str) -> Self {
        IndexNode { y, visible, search_text: None, kind: IndexNodeKind::SectionTitle(text.to_string()), children: Vec::new() }
    }

    pub fn button(y: i32, visible: bool, text: &str) -> Self {
        IndexNode { y, visible, search_text: None, kind: IndexNodeKind::Button(text.to_string()), children: Vec::new() }
    }

    pub fn label(y: i32, visible: bool, text: &str) -> Self {
        IndexNode { y, visible, search_text: None, kind: IndexNodeKind::Label { text: text.to_string(), editable: false }, children: Vec::new() }
    }

    pub fn editor_like(y: i32, visible: bool, children: Vec<IndexNode>) -> Self {
        IndexNode { y, visible, search_text: None, kind: IndexNodeKind::EditorLike, children }
    }

    pub fn with_search_text(mut self, english: &str) -> Self {
        self.search_text = Some(english.to_string());
        self
    }

    pub fn with_children(mut self, children: Vec<IndexNode>) -> Self {
        self.children = children;
        self
    }
}

/// Walks a page as `collectOptions` does: an invisible node (other than the page itself) and its
/// subtree are skipped; a section title ends a section; an editor-like node is never listed nor
/// descended into; a button's text or a label's caption (see [`collect`]) longer than two
/// characters is listed and not descended into; anything else descends into its children.
/// Returns the options and the section titles, each with the node's `y`.
pub fn collect_options(root: &IndexNode, page: SettingsPage) -> (Vec<(i32, SettingsOption)>, Vec<(i32, String)>) {
    let mut found = Vec::new();
    let mut titles = Vec::new();
    collect(root, page, true, &mut found, &mut titles);
    (found, titles)
}

fn collect(node: &IndexNode, page: SettingsPage, is_page: bool, out: &mut Vec<(i32, SettingsOption)>, titles: &mut Vec<(i32, String)>) {
    if !is_page && !node.visible {
        return;
    }
    let text: String = match &node.kind {
        IndexNodeKind::SectionTitle(title) => {
            titles.push((node.y, title.clone()));
            return;
        }
        IndexNodeKind::EditorLike => return,
        IndexNodeKind::Button(text) => text.clone(),
        IndexNodeKind::Label { text, editable } => {
            let t = text.trim();
            // a row's caption, not a note under a control (a note is a sentence) nor a value read-out
            if *editable
                || t.chars().count() > MAX_CAPTION_LENGTH
                || t.ends_with('.')
                || t.contains('\n')
                || t.chars().all(|c| "0123456789.,:-+% ms".contains(c))
            {
                return;
            }
            t.to_string()
        }
        IndexNodeKind::Container => String::new(),
    };
    let text = text.trim().to_string();
    if text.chars().count() > MIN_TEXT_LENGTH {
        out.push((
            node.y,
            SettingsOption {
                page,
                text,
                section: String::new(),
                english: node.search_text.clone().unwrap_or_default(),
            },
        ));
        return; // (a button's own label is not listed again)
    }
    for child in &node.children {
        collect(child, page, false, out, titles);
    }
}

// --- the index file ----------------------------------------------------------------------------

/// The stamp on the index file's first line: the app version and the language.
pub fn index_stamp(version: &str, language: &str) -> String {
    format!("{version} {language}")
}

/// What the file may not hold inside a field: a tab or a line break becomes a space
/// (`replaceCharacters ("\t\n\r", "   ")`).
pub fn clean_index_field(text: &str) -> String {
    text.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect()
}

/// The whole index file: the stamp, then one line per option,
/// `page \t section \t text \t english` (page as its enum index).
pub fn index_file_text(version: &str, language: &str, options: &[SettingsOption]) -> String {
    let mut text = index_stamp(version, language);
    text.push('\n');
    for o in options {
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            o.page.index(),
            clean_index_field(&o.section),
            clean_index_field(&o.text),
            clean_index_field(&o.english)
        ));
    }
    text
}

/// JUCE's `String::getIntValue`: the leading signed decimal number, 0 when there is none.
fn juce_int_value(text: &str) -> i32 {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return 0;
    }
    let value = digits.parse::<i64>().unwrap_or(i64::MAX);
    if negative {
        if value >= -(i32::MIN as i64) { i32::MIN } else { -(value as i32) }
    } else {
        value.min(i32::MAX as i64) as i32
    }
}

/// Reads an index file back (`loadIndex`): `None` when it has fewer than two lines or another
/// stamp (the cache is untouched then, as in the C++); otherwise the options it lists, skipping
/// a line with fewer than four fields or a page outside `0 .. SettingsPage::link + 1`. The
/// fields on disk are page, section, text, english.
pub fn parse_index_text(text: &str, version: &str, language: &str) -> Option<Vec<SettingsOption>> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() < 2 || lines[0] != index_stamp(version, language) {
        return None;
    }
    let mut options = Vec::new();
    for line in &lines[1..] {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 4 {
            continue;
        }
        let page = juce_int_value(fields[0]);
        let Some(page) = SettingsPage::from_index(page) else { continue };
        options.push(SettingsOption {
            page,
            text: fields[2].to_string(),
            section: fields[1].to_string(),
            english: fields[3].to_string(),
        });
    }
    Some(options)
}

// --- the cache -----------------------------------------------------------------------------------

/// The cached index and the language it was read (or built) in: `indexCache` / `indexLanguage`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsOptionsIndex {
    pub options: Vec<SettingsOption>,
    pub language: String,
}

/// Where [`SettingsOptionsIndex::ensure`] got the options: the memory cache, the index
/// file, or a fresh walk of the pages (the caller then writes [`SettingsOptionsIndex::save_text`]
/// to the file, as `saveIndex` does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexOrigin {
    Cached,
    Loaded,
    Built,
}

impl SettingsOptionsIndex {
    pub fn new() -> Self {
        SettingsOptionsIndex::default()
    }

    /// Whether the cache already serves `language` (`settingsOptions`' first test).
    pub fn is_cached_for(&self, language: &str) -> bool {
        !self.options.is_empty() && self.language == language
    }

    /// How many options the index lists on `page` (the selftest wants at least two on the
    /// pages that hold options).
    pub fn count_on(&self, page: SettingsPage) -> usize {
        self.options.iter().filter(|o| o.page == page).count()
    }

    /// Loads an index file's text (`loadIndex`): false when the stamp does not match or nothing
    /// valid is listed, and the cache is then left as it was — except that a matching stamp with
    /// no valid line still replaces the cache and records the language before reporting false.
    pub fn load_text(&mut self, text: &str, version: &str, language: &str) -> bool {
        let Some(options) = parse_index_text(text, version, language) else { return false };
        self.options = options;
        self.language = language.to_string();
        !self.options.is_empty()
    }

    /// The text `saveIndex` writes for the cache.
    pub fn save_text(&self, version: &str, language: &str) -> String {
        index_file_text(version, language, &self.options)
    }

    /// The cache decision of `settingsOptions` (and `indexOpenSettings`, which builds from the
    /// open window's pages instead of a made-off-screen panel — the same decision): serve the
    /// cache when it already holds `language`; else load `file_text` (`None` stands for a
    /// missing/unreadable file) when its stamp matches and it lists an option; else run
    /// `build`, which rebuilds the cache from pages (see [`SettingsOptionsIndex::index_pages`]).
    pub fn ensure(&mut self, version: &str, language: &str, file_text: Option<&str>, build: impl FnOnce(&mut Self)) -> IndexOrigin {
        if self.is_cached_for(language) {
            return IndexOrigin::Cached;
        }
        if let Some(text) = file_text {
            if self.load_text(text, version, language) {
                return IndexOrigin::Loaded;
            }
        }
        build(self);
        IndexOrigin::Built
    }

    /// Rebuilds the cache from pages already made (`indexSettingsPanel`, the component juggling
    /// aside): per page, the options sorted top to bottom (stable), each under the last section
    /// title at or above it; an option already listed on the same page is not listed twice.
    pub fn index_pages(&mut self, language: &str, pages: &[(SettingsPage, IndexNode)]) {
        self.options.clear();
        self.language = language.to_string();
        for (page, root) in pages {
            let (mut found, mut titles) = collect_options(root, *page);
            found.sort_by_key(|f| f.0); // stable
            titles.sort_by_key(|t| t.0);
            for (y, option) in &mut found {
                for (title_y, title) in &titles {
                    if *title_y <= *y {
                        option.section = title.clone();
                    }
                }
                let already = self.options.iter().any(|o| o.page == option.page && o.text == option.text);
                if !already {
                    self.options.push(option.clone());
                }
            }
        }
    }
}

// --- the command palette's Settings rows ---------------------------------------------------------

/// What running a Settings palette row does in `MainComponent::commandPaletteItems` (§4/§4b):
/// open the page, or open it and reveal the option there (`revealInSettings`; its result is ignored).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPaletteAction {
    OpenPage(SettingsPage),
    RevealOption { page: SettingsPage, caption: String },
}

/// One palette row for a Settings page or option: the `actionsearch::Entry` it shows in the palette
/// and the [`SettingsPaletteAction`] Enter runs.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPaletteItem {
    pub entry: Entry,
    pub action: SettingsPaletteAction,
}

/// The host the palette rows run against (the `SafePointer<MainComponent>` of the C++ lambdas, and
/// the open Settings window `revealInSettings` works on).
pub trait SettingsPaletteHost {
    /// Whether the main window is still there.
    fn present(&self) -> bool;
    /// `MainComponent::openSettings`.
    fn open_settings(&mut self, page: SettingsPage);
    /// `revealInSettings`: show `page` with `caption` outlined.
    fn reveal_in_settings(&mut self, page: SettingsPage, caption: &str) -> bool;
}

/// Runs a palette row as its C++ lambda does: nothing (false) when the window is gone; a page row
/// opens its page; an option row opens its page, then reveals the caption — and reports ran either
/// way, whatever `reveal_in_settings` answered.
pub fn run_settings_palette_item(item: &SettingsPaletteItem, host: &mut impl SettingsPaletteHost) -> bool {
    if !host.present() {
        return false;
    }
    match &item.action {
        SettingsPaletteAction::OpenPage(page) => host.open_settings(*page),
        SettingsPaletteAction::RevealOption { page, caption } => {
            host.open_settings(*page);
            host.reveal_in_settings(*page, caption);
        }
    }
    true
}

/// §4's row for one page: id and English name from the page's (English) name, the shown text from
/// the translated "Settings" and page name the caller passes.
pub fn settings_page_item(page: SettingsPage, settings_word: &str, page_word: &str) -> SettingsPaletteItem {
    SettingsPaletteItem {
        entry: Entry {
            kind: Kind::Setting,
            id: format!("settings:{}", page.name()),
            english: format!("Settings: {}", page.name()),
            text: format!("{settings_word}: {page_word}"),
            enabled: true,
            ..Entry::default()
        },
        action: SettingsPaletteAction::OpenPage(page),
    }
}

/// §4b's row for one indexed option: `setting:<page index>:<text>`, its place as
/// "Settings > <page> [> <section>]", and opening that page with the option revealed.
pub fn settings_option_item(option: &SettingsOption, settings_word: &str, page_word: &str) -> SettingsPaletteItem {
    let mut where_ = format!("{settings_word} > {page_word}");
    if !option.section.is_empty() {
        where_.push_str(" > ");
        where_.push_str(&option.section);
    }
    SettingsPaletteItem {
        entry: Entry {
            kind: Kind::Setting,
            id: format!("setting:{}:{}", option.page.index(), option.text),
            text: option.text.clone(),
            english: option.english.clone(),
            where_,
            enabled: true,
            ..Entry::default()
        },
        action: SettingsPaletteAction::RevealOption { page: option.page, caption: option.text.clone() },
    }
}

/// §4 then §4b, as `commandPaletteItems` appends them: one row per page in tab order
/// (`settings_panel::TAB_ORDER`, the order of the C++ `pages[]` array), then one per option, in the
/// index's order. `page_word` translates a page's name for the shown text/place.
pub fn settings_palette_items(
    options: &[SettingsOption],
    settings_word: &str,
    page_word: impl Fn(SettingsPage) -> String,
) -> Vec<SettingsPaletteItem> {
    let mut items: Vec<SettingsPaletteItem> = crate::settings_panel::TAB_ORDER
        .iter()
        .map(|&page| settings_page_item(page, settings_word, &page_word(page)))
        .collect();
    items.extend(options.iter().map(|o| settings_option_item(o, settings_word, &page_word(o.page))));
    items
}

/// The page `MainComponent::openSettings` shows for a raw page number: clamped into
/// `0 ..= SettingsPage::Link` (`jlimit (0, (int) SettingsPage::link, page)`).
pub fn clamp_settings_page(raw: i32) -> SettingsPage {
    SettingsPage::from_index(raw.clamp(0, SettingsPage::Link.index())).unwrap_or_default()
}

/// `shownSettingsPage`: the open panel's page as its enum index, or -1 when no Settings window is open.
pub fn shown_settings_page(panel: Option<&SettingsPanelModel>) -> i32 {
    panel.map_or(-1, |p| p.current_page().index())
}

/// `switchSettingsPage`: false when no Settings window is open; else show `page` there (bringing the
/// window to the front is host glue) and report true.
pub fn switch_settings_page(panel: Option<&mut SettingsPanelModel>, page: SettingsPage) -> bool {
    match panel {
        Some(p) => {
            p.show_page(page);
            true
        }
        None => false,
    }
}

/// `SettingsPanel::reveal`: show `page`, then the find bar's match on that page whose text is
/// `caption` (else its first match there) is shown and outlined. `pages` are the find bar's pages in
/// the panel's tab order. False — the page shown and the find bar unchanged — when the panel has
/// no such page (the C++ `showPage`/`reveal` loops search the panel's own `pages`, so the tab is
/// that page's position there, not its place in [`crate::settings_panel::TAB_ORDER`]).
pub fn reveal_option(
    panel: &mut SettingsPanelModel,
    find: &mut FindModel,
    pages: &[FindNode],
    page: SettingsPage,
    caption: &str,
) -> bool {
    let Some(tab) = panel.pages.iter().position(|p| *p == page) else { return false };
    panel.current_tab = tab as i32; // showPage(page)
    if tab >= pages.len() {
        return false;
    }
    find.reveal(pages, tab, caption)
}

/// `revealInSettings`: false when no Settings window is open (the find bar is then untouched).
pub fn reveal_in_settings(
    panel: Option<&mut SettingsPanelModel>,
    find: &mut FindModel,
    pages: &[FindNode],
    page: SettingsPage,
    caption: &str,
) -> bool {
    match panel {
        Some(p) => reveal_option(p, find, pages, page, caption),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{FindModel, FindNode};

    fn opt(page: SettingsPage, text: &str, section: &str, english: &str) -> SettingsOption {
        SettingsOption { page, text: text.to_string(), section: section.to_string(), english: english.to_string() }
    }

    #[test]
    fn collect_lists_captions_and_titles_and_skips_the_rest() {
        let root = IndexNode::container(
            0,
            false, // the page itself is walked even when not showing
            vec![
                IndexNode::section_title(10, true, "Audio"),
                IndexNode::button(20, true, "Buffer size").with_search_text("Buffer size (samples)"),
                // a two-letter button is not listed, but its children still are
                IndexNode::button(30, true, "OK").with_children(vec![IndexNode::button(31, true, "Child of a short button")]),
                IndexNode::label(40, true, "  Sample rate  "),
                // filtered-out labels end the walk there: their children are not listed either
                IndexNode::label(50, true, "This is a sentence.").with_children(vec![IndexNode::button(51, true, "Unlisted child")]),
                IndexNode::label(60, true, &"A".repeat(65)),
                IndexNode::label(70, true, "48000"),
                IndexNode::label(80, true, "Two\nlines"),
                // an editable label is a field, not a caption
                IndexNode {
                    y: 90,
                    visible: true,
                    search_text: None,
                    kind: IndexNodeKind::Label { text: "Editable caption".to_string(), editable: true },
                    children: vec![],
                },
                // a short caption passes the filter, so its children are walked
                IndexNode::label(100, true, "Ab").with_children(vec![IndexNode::button(101, true, "Child of a short label")]),
                // editors and combo/list boxes are never listed, nor descended into
                IndexNode::editor_like(110, true, vec![IndexNode::button(111, true, "Unlisted editor child")]),
                // an invisible subtree is skipped whole
                IndexNode::container(120, false, vec![IndexNode::button(121, true, "Unlisted hidden child")]),
                IndexNode::button(130, true, "  Trimmed button  "),
            ],
        );
        let (found, titles) = collect_options(&root, SettingsPage::Audio);
        assert_eq!(titles, vec![(10, "Audio".to_string())]);
        let got: Vec<(i32, String, String)> = found.iter().map(|(y, o)| (*y, o.text.clone(), o.english.clone())).collect();
        assert_eq!(
            got,
            vec![
                (20, "Buffer size".to_string(), "Buffer size (samples)".to_string()),
                (31, "Child of a short button".to_string(), String::new()),
                (40, "Sample rate".to_string(), String::new()),
                (100 + 1, "Child of a short label".to_string(), String::new()),
                (130, "Trimmed button".to_string(), String::new()),
            ]
        );
        assert!(found.iter().all(|(_, o)| o.page == SettingsPage::Audio && o.section.is_empty()));
    }

    #[test]
    fn indexing_sorts_assigns_sections_and_deduplicates() {
        let audio = IndexNode::container(
            0,
            true,
            vec![
                IndexNode::button(60, true, "Output"),
                IndexNode::section_title(50, true, "Outputs"),
                IndexNode::button(5, true, "Before sections"),
                IndexNode::section_title(10, true, "Inputs"),
                IndexNode::button(10, true, "At the title"),
                IndexNode::button(70, true, "Output"), // a duplicate caption on the same page
            ],
        );
        let midi = IndexNode::container(0, true, vec![IndexNode::button(10, true, "Output")]);
        let mut index = SettingsOptionsIndex::new();
        index.index_pages("en", &[(SettingsPage::Audio, audio), (SettingsPage::Midi, midi)]);
        assert_eq!(index.language, "en");
        assert_eq!(
            index.options,
            vec![
                opt(SettingsPage::Audio, "Before sections", "", ""),
                opt(SettingsPage::Audio, "At the title", "Inputs", ""),
                // the same text on another page is a different option
                opt(SettingsPage::Audio, "Output", "Outputs", ""),
                opt(SettingsPage::Midi, "Output", "", ""),
            ]
        );
        assert_eq!(index.count_on(SettingsPage::Audio), 3);
        assert_eq!(index.count_on(SettingsPage::Midi), 1);
        assert_eq!(index.count_on(SettingsPage::General), 0);
    }

    #[test]
    fn the_index_file_is_the_stamp_then_page_section_text_english() {
        let options = vec![
            opt(SettingsPage::Audio, "Buffer size", "Device", "Buffer size (samples)"),
            opt(SettingsPage::Midi, "Input devices", "", ""),
        ];
        assert_eq!(
            index_file_text("0.1.0", "en", &options),
            "0.1.0 en\n4\tDevice\tBuffer size\tBuffer size (samples)\n5\t\tInput devices\t\n"
        );
        // tabs and line breaks inside a field become spaces
        assert_eq!(clean_index_field("a\tb\nc\rd"), "a b c d");
        let messy = vec![opt(SettingsPage::General, "Show\ttips", "Hints\nnow", "")];
        let text = index_file_text("0.1.0", "pt-BR", &messy);
        assert_eq!(parse_index_text(&text, "0.1.0", "pt-BR"), Some(vec![opt(SettingsPage::General, "Show tips", "Hints now", "")]));
    }

    #[test]
    fn loading_checks_the_stamp_and_the_page_range() {
        // a foreign stamp, or a file with no second line, is not this index
        assert_eq!(parse_index_text("9.9.9 en\n4\tS\tT\tE\n", "0.1.0", "en"), None);
        assert_eq!(parse_index_text("0.1.0 en\n", "0.1.0", "en"), None);
        assert_eq!(parse_index_text("", "0.1.0", "en"), None);
        // lines with < 4 fields, page 9 and a negative page are skipped; the rest map back
        // (section and text swap places on disk), and getIntValue reads a leading number
        let text = "0.1.0 en\n3\tAudio\tBuffer size\tBuffer\n9\tS\tNinth\tE\n-1\tS\tNegative\tE\n4\tshort\nx\tZero\tPage zero\tE\n5abc\tMidi\tDevices\t\n";
        assert_eq!(
            parse_index_text(text, "0.1.0", "en"),
            Some(vec![
                opt(SettingsPage::General, "Buffer size", "Audio", "Buffer"),
                opt(SettingsPage::Project, "Page zero", "Zero", "E"),
                opt(SettingsPage::Midi, "Devices", "Midi", ""),
            ])
        );
    }

    #[test]
    fn a_failed_load_leaves_the_cache_and_an_empty_one_reports_false() {
        let mut index = SettingsOptionsIndex::new();
        index.index_pages("en", &[(SettingsPage::Audio, IndexNode::container(0, true, vec![IndexNode::button(1, true, "Buffer size")]))]);
        let kept = index.clone();
        assert!(!index.load_text("9.9.9 en\n4\tS\tT\tE\n", "0.1.0", "en"));
        assert_eq!(index, kept);
        // a matching stamp with nothing valid in it replaces the cache, records the language,
        // and still reports false (the C++ returns !cached.empty())
        assert!(!index.load_text("0.1.0 en\n9\tS\tT\tE\n", "0.1.0", "en"));
        assert!(index.options.is_empty());
        assert_eq!(index.language, "en");
        assert!(!index.is_cached_for("en"));
    }

    #[test]
    fn the_cache_serves_only_its_own_language_and_saves_round_trip() {
        let mut index = SettingsOptionsIndex::new();
        assert!(!index.is_cached_for("en"));
        index.index_pages(
            "en",
            &[(SettingsPage::Audio, IndexNode::container(0, true, vec![IndexNode::section_title(0, true, "Device"), IndexNode::button(5, true, "Buffer size")]))],
        );
        assert!(index.is_cached_for("en"));
        assert!(!index.is_cached_for("pt-BR"));
        let text = index.save_text("0.1.0", "en");
        let mut loaded = SettingsOptionsIndex::new();
        assert!(loaded.load_text(&text, "0.1.0", "en"));
        assert_eq!(loaded.options, index.options);
    }

    #[test]
    fn ensure_serves_the_cache_without_reading_or_building() {
        use std::cell::Cell;
        let mut index = SettingsOptionsIndex::new();
        index.index_pages("en", &[(SettingsPage::Audio, IndexNode::container(0, true, vec![IndexNode::button(1, true, "Buffer size")]))]);
        let built = Cell::new(false);
        // a matching-stamp file in another language and a build that would change everything:
        // neither is consulted while the cache serves "en" (settingsOptions' first test)
        let origin = index.ensure("0.1.0", "en", Some("0.1.0 en\n5\tMidi\tDevices\t\n"), |index| {
            built.set(true);
            index.options.clear();
        });
        assert_eq!(origin, IndexOrigin::Cached);
        assert!(!built.get());
        assert_eq!(index.options, vec![opt(SettingsPage::Audio, "Buffer size", "", "")]);
        // and the same file loads when the cache does not already serve the language
        let mut index = SettingsOptionsIndex::default();
        assert_eq!(index.ensure("0.1.0", "en", Some("0.1.0 en\n5\tMidi\tDevices\t\n"), |_| panic!("built over a loaded index")), IndexOrigin::Loaded);
        assert_eq!(index.options, vec![opt(SettingsPage::Midi, "Devices", "Midi", "")]);
        assert_eq!(index.language, "en");
    }

    #[test]
    fn ensure_builds_when_the_file_is_missing_foreign_or_lists_nothing() {
        let build = |index: &mut SettingsOptionsIndex| {
            index.index_pages("en", &[(SettingsPage::Audio, IndexNode::container(0, true, vec![IndexNode::button(1, true, "Buffer size")]))]);
        };
        for file_text in [None, Some("9.9.9 en\n4\tS\tT\tE\n"), Some("0.1.0 en\n9\tS\tT\tE\n"), Some("")] {
            let mut index = SettingsOptionsIndex::new();
            assert_eq!(index.ensure("0.1.0", "en", file_text, build), IndexOrigin::Built, "file: {file_text:?}");
            assert!(index.is_cached_for("en"));
            assert_eq!(index.options, vec![opt(SettingsPage::Audio, "Buffer size", "", "")]);
        }
        // a cache built for another language is rebuilt, not served
        let mut index = SettingsOptionsIndex::new();
        index.index_pages("pt-BR", &[(SettingsPage::Midi, IndexNode::container(0, true, vec![IndexNode::button(1, true, "Dispositivos")]))]);
        assert_eq!(index.ensure("0.1.0", "en", None, build), IndexOrigin::Built);
        assert_eq!(index.options, vec![opt(SettingsPage::Audio, "Buffer size", "", "")]);
    }

    // Optionsux190qx §2, second half: every indexed option is found by the Settings search on
    // its page (here on synthetic pages, the real ones being JUCE widgets).
    #[test]
    fn every_indexed_option_is_found_by_the_find_bar() {
        let pages = [
            (SettingsPage::Audio, IndexNode::container(0, true, vec![IndexNode::button(10, true, "Buffer size"), IndexNode::button(20, true, "Sample rate")])),
            (SettingsPage::Midi, IndexNode::container(0, true, vec![IndexNode::label(10, true, "Input devices"), IndexNode::label(20, true, "Velocity curve")])),
        ];
        let mut index = SettingsOptionsIndex::new();
        index.index_pages("en", &pages);
        // at least two options on each page, as the selftest wants of the real pages
        for page in [SettingsPage::Audio, SettingsPage::Midi] {
            assert!(index.count_on(page) >= 2, "no options indexed on {}", page.name());
        }
        let find_pages: Vec<FindNode> = pages
            .iter()
            .map(|(_, root)| {
                // the find bar reads captions, tooltips and search words: here, the captions
                let children = root.children.iter().map(|c| {
                    let text = match &c.kind {
                        IndexNodeKind::Button(t) | IndexNodeKind::Label { text: t, .. } => t.clone(),
                        _ => String::new(),
                    };
                    FindNode::leaf(c.y, &text, &text)
                }).collect();
                FindNode::with_children(0, "", "", children)
            })
            .collect();
        let mut find = FindModel::default();
        for (i, option) in index.options.iter().enumerate() {
            let page_index = pages.iter().position(|(p, _)| *p == option.page).unwrap();
            find.search(&find_pages, &option.text, page_index, false);
            assert!(!find.matches.is_empty(), "option {i} ({}) not found by the Settings search", option.text);
            assert!(find.matches.iter().any(|m| m.page == page_index && m.text == option.text));
        }
    }

    // --- the command palette's Settings rows (MainComponent::commandPaletteItems §4/§4b) --------

    #[test]
    fn section_4_page_rows_follow_the_cpp_pages_array() {
        // §4's pages[] in MainComponent.cpp, in order, with their English names
        let expected = [
            (SettingsPage::Midi, "MIDI"),
            (SettingsPage::Audio, "Audio"),
            (SettingsPage::General, "General"),
            (SettingsPage::Files, "Files"),
            (SettingsPage::Theme, "Theme"),
            (SettingsPage::Project, "Project"),
            (SettingsPage::Info, "Info"),
            (SettingsPage::Link, "Ableton Link"),
            (SettingsPage::Extras, "LYNX extras"),
        ];
        assert_eq!(crate::settings_panel::TAB_ORDER, expected.map(|(p, _)| p));
        for (page, name) in expected {
            let item = settings_page_item(page, "Einstellungen", "Seite");
            assert_eq!(item.entry.kind, Kind::Setting);
            assert_eq!(item.entry.id, format!("settings:{name}"));
            assert_eq!(item.entry.english, format!("Settings: {name}"));
            assert_eq!(item.entry.text, "Einstellungen: Seite"); // tr("Settings") + ": " + tr(name)
            assert_eq!(item.entry.where_, "");
            assert_eq!(item.entry.state, "");
            assert!(item.entry.enabled);
            assert_eq!(item.action, SettingsPaletteAction::OpenPage(page));
        }
        // the shown page word is the caller's translation of that page's name
        assert_eq!(settings_page_item(SettingsPage::Audio, "Settings", "Audio").entry.text, "Settings: Audio");
    }

    #[test]
    fn section_4b_option_rows_carry_the_place_and_the_reveal_action() {
        let with_section = opt(SettingsPage::Audio, "Buffer size", "Device", "Buffer size (samples)");
        let item = settings_option_item(&with_section, "Settings", "Audio");
        assert_eq!(item.entry.kind, Kind::Setting);
        assert_eq!(item.entry.id, "setting:4:Buffer size"); // setting:<page enum index>:<text>
        assert_eq!(item.entry.text, "Buffer size");
        assert_eq!(item.entry.english, "Buffer size (samples)");
        assert_eq!(item.entry.where_, "Settings > Audio > Device");
        assert!(item.entry.enabled);
        assert_eq!(
            item.action,
            SettingsPaletteAction::RevealOption { page: SettingsPage::Audio, caption: "Buffer size".to_string() }
        );

        // no section: the place ends at the page, no trailing " > "
        let bare = opt(SettingsPage::Midi, "Input devices", "", "");
        let item = settings_option_item(&bare, "Configurações", "MIDI");
        assert_eq!(item.entry.id, "setting:5:Input devices");
        assert_eq!(item.entry.where_, "Configurações > MIDI");
        assert_eq!(item.entry.english, "");
        assert_eq!(
            item.action,
            SettingsPaletteAction::RevealOption { page: SettingsPage::Midi, caption: "Input devices".to_string() }
        );
    }

    #[test]
    fn palette_items_are_the_pages_then_the_options_in_index_order() {
        let options = vec![
            opt(SettingsPage::Audio, "Buffer size", "Device", ""),
            opt(SettingsPage::Midi, "Input devices", "", ""),
            opt(SettingsPage::Audio, "Sample rate", "", ""),
        ];
        let items = settings_palette_items(&options, "Settings", |page| page.name().to_string());
        assert_eq!(items.len(), 9 + options.len());
        let page_ids: Vec<&str> = items[..9].iter().map(|i| i.entry.id.as_str()).collect();
        assert_eq!(page_ids[0], "settings:MIDI");
        assert_eq!(page_ids[8], "settings:LYNX extras");
        assert!(items[..9].iter().all(|i| matches!(i.action, SettingsPaletteAction::OpenPage(_))));
        let option_ids: Vec<&str> = items[9..].iter().map(|i| i.entry.id.as_str()).collect();
        assert_eq!(option_ids, ["setting:4:Buffer size", "setting:5:Input devices", "setting:4:Sample rate"]);
        assert_eq!(items[9].entry.where_, "Settings > Audio > Device");
        // an empty index still lists the nine pages
        assert_eq!(settings_palette_items(&[], "Settings", |p| p.name().to_string()).len(), 9);
    }

    #[derive(Default)]
    struct RecordingHost {
        present: bool,
        reveal_answer: bool,
        calls: Vec<String>,
    }

    impl SettingsPaletteHost for RecordingHost {
        fn present(&self) -> bool {
            self.present
        }
        fn open_settings(&mut self, page: SettingsPage) {
            self.calls.push(format!("open:{}", page.name()));
        }
        fn reveal_in_settings(&mut self, page: SettingsPage, caption: &str) -> bool {
            self.calls.push(format!("reveal:{}:{caption}", page.name()));
            self.reveal_answer
        }
    }

    #[test]
    fn running_a_row_without_the_window_does_nothing() {
        // the C++ lambdas guard on the SafePointer<MainComponent>: gone means false, no calls
        let mut host = RecordingHost::default();
        let page_item = settings_page_item(SettingsPage::Audio, "Settings", "Audio");
        assert!(!run_settings_palette_item(&page_item, &mut host));
        let option_item = settings_option_item(&opt(SettingsPage::Audio, "Buffer size", "Device", ""), "Settings", "Audio");
        assert!(!run_settings_palette_item(&option_item, &mut host));
        assert!(host.calls.is_empty());
    }

    #[test]
    fn running_a_page_row_opens_it_and_running_an_option_row_opens_then_reveals() {
        let mut host = RecordingHost { present: true, ..Default::default() };
        let page_item = settings_page_item(SettingsPage::Theme, "Settings", "Theme");
        assert!(run_settings_palette_item(&page_item, &mut host));
        assert_eq!(host.calls, ["open:Theme"]);

        // §4b ignores revealInSettings' answer: the row still reports ran
        let mut host = RecordingHost { present: true, reveal_answer: false, ..Default::default() };
        let option_item = settings_option_item(&opt(SettingsPage::Audio, "Buffer size", "Device", ""), "Settings", "Audio");
        assert!(run_settings_palette_item(&option_item, &mut host));
        assert_eq!(host.calls, ["open:Audio", "reveal:Audio:Buffer size"]);
    }

    #[test]
    fn open_settings_clamps_the_raw_page_into_the_enum_range() {
        // jlimit(0, (int) SettingsPage::link, page): link is enum index 8
        assert_eq!(SettingsPage::Link.index(), 8);
        assert_eq!(clamp_settings_page(i32::MIN), SettingsPage::Project);
        assert_eq!(clamp_settings_page(-1), SettingsPage::Project);
        assert_eq!(clamp_settings_page(0), SettingsPage::Project);
        assert_eq!(clamp_settings_page(3), SettingsPage::General);
        assert_eq!(clamp_settings_page(8), SettingsPage::Link);
        assert_eq!(clamp_settings_page(9), SettingsPage::Link);
        assert_eq!(clamp_settings_page(i32::MAX), SettingsPage::Link);
    }

    #[test]
    fn shown_and_switch_settings_page_follow_whether_a_window_is_open() {
        assert_eq!(shown_settings_page(None), -1);
        assert!(!switch_settings_page(None, SettingsPage::Audio));

        let mut panel = SettingsPanelModel::default();
        assert_eq!(shown_settings_page(Some(&panel)), SettingsPage::Midi.index());
        assert!(switch_settings_page(Some(&mut panel), SettingsPage::Theme));
        assert_eq!(panel.current_page(), SettingsPage::Theme);
        assert_eq!(shown_settings_page(Some(&panel)), SettingsPage::Theme.index());
    }

    fn find_pages() -> Vec<FindNode> {
        // one find page per tab, in TAB_ORDER; only MIDI (tab 0) and Audio (tab 1) hold controls
        let page = |leaves: &[(&str, i32)]| {
            FindNode::with_children(0, "", "", leaves.iter().map(|(t, y)| FindNode::leaf(*y, t, t)).collect())
        };
        let mut pages: Vec<FindNode> = (0..9).map(|_| page(&[])).collect();
        pages[0] = page(&[("Input devices", 10), ("Velocity curve", 20)]);
        pages[1] = page(&[("Buffer size", 10), ("Sample rate", 20), ("Output device", 30)]);
        pages
    }

    #[test]
    fn reveal_in_settings_shows_the_page_and_outlines_the_exact_caption() {
        let mut panel = SettingsPanelModel::default();
        let mut find = FindModel::default();
        assert!(reveal_in_settings(Some(&mut panel), &mut find, &find_pages(), SettingsPage::Audio, "Sample rate"));
        assert_eq!(panel.current_page(), SettingsPage::Audio);
        assert_eq!(find.current_match().map(|m| (m.page, m.text.as_str())), Some((1, "Sample rate")));
    }

    #[test]
    fn reveal_falls_back_to_the_first_match_on_the_page_and_misses_cleanly() {
        let pages = find_pages();
        let mut panel = SettingsPanelModel::default();
        let mut find = FindModel::default();
        // "Buffer" matches "Buffer size" by search but is not its text: first match on the page
        assert!(reveal_in_settings(Some(&mut panel), &mut find, &pages, SettingsPage::Audio, "Buffer"));
        assert_eq!(panel.current_page(), SettingsPage::Audio);
        assert_eq!(find.current_match().map(|m| m.text.as_str()), Some("Buffer size"));

        // no match anywhere for the caption: false, but the page was shown first (C++ showPage)
        let mut panel = SettingsPanelModel::default();
        let mut find = FindModel::default();
        assert!(!reveal_in_settings(Some(&mut panel), &mut find, &pages, SettingsPage::Midi, "No such caption"));
        assert_eq!(panel.current_page(), SettingsPage::Midi);
        assert!(find.matches.is_empty());
        assert_eq!(find.current, -1);
    }

    #[test]
    fn reveal_without_a_window_or_its_page_leaves_everything_untouched() {
        let pages = find_pages();
        // no Settings window open: false, and the find bar keeps its previous search
        let mut find = FindModel::default();
        find.search(&pages, "Buffer", 0, false);
        let kept = (find.matches.clone(), find.current);
        assert!(!reveal_in_settings(None, &mut find, &pages, SettingsPage::Audio, "Buffer size"));
        assert_eq!((find.matches, find.current), kept);

        // a panel that has no Audio page: false, tab and find bar unchanged
        let mut panel = SettingsPanelModel { pages: vec![SettingsPage::Midi], current_tab: 0, find_right_inset: 0 };
        let mut find = FindModel::default();
        find.search(&pages, "Buffer", 0, false);
        let kept = (find.matches.clone(), find.current);
        assert!(!reveal_in_settings(Some(&mut panel), &mut find, &pages, SettingsPage::Audio, "Buffer size"));
        assert_eq!(panel.current_tab, 0);
        assert_eq!((find.matches, find.current), kept);
    }

    #[test]
    fn reveal_past_the_find_pages_reports_false_after_showing_the_page() {
        // inconsistent inputs cannot happen in the C++ (its find pages are the tabs), but the
        // guard must not search beyond them; showPage has already happened, as in the C++
        let mut panel = SettingsPanelModel::default();
        let mut find = FindModel::default();
        let only_midi = find_pages()[..1].to_vec();
        assert!(!reveal_in_settings(Some(&mut panel), &mut find, &only_midi, SettingsPage::Audio, "Buffer size"));
        assert_eq!(panel.current_page(), SettingsPage::Audio);
        assert!(find.matches.is_empty());
    }
}

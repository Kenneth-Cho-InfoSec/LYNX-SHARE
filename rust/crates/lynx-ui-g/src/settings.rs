//! The Settings window's model: its pages, what a reset keeps, the General page's options and the
//! find bar's matching. Port of the logic of `src/ui/SettingsDialog.cpp` and `src/ui/SettingsPages.cpp`
//! (the JUCE widgets are host glue and are not ported).

use crate::dialog_rules;
use lynx_core::preferences as prefs;

// --- pages --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SettingsPage {
    Project,
    Info,
    Files,
    General,
    Audio,
    Midi,
    Theme,
    Extras,
    Link,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 9] = [
        SettingsPage::Project,
        SettingsPage::Info,
        SettingsPage::Files,
        SettingsPage::General,
        SettingsPage::Audio,
        SettingsPage::Midi,
        SettingsPage::Theme,
        SettingsPage::Extras,
        SettingsPage::Link,
    ];

    pub fn index(self) -> i32 {
        match self {
            SettingsPage::Project => 0,
            SettingsPage::Info => 1,
            SettingsPage::Files => 2,
            SettingsPage::General => 3,
            SettingsPage::Audio => 4,
            SettingsPage::Midi => 5,
            SettingsPage::Theme => 6,
            SettingsPage::Extras => 7,
            SettingsPage::Link => 8,
        }
    }

    pub fn from_index(i: i32) -> Option<SettingsPage> {
        SettingsPage::ALL.get(usize::try_from(i).ok()?).copied()
    }

    /// The page's name as its tab shows it.
    pub fn name(self) -> &'static str {
        match self {
            SettingsPage::Midi => "MIDI",
            SettingsPage::Audio => "Audio",
            SettingsPage::General => "General",
            SettingsPage::Files => "Files",
            SettingsPage::Theme => "Theme",
            SettingsPage::Project => "Project",
            SettingsPage::Info => "Info",
            SettingsPage::Link => "Ableton Link",
            SettingsPage::Extras => "LYNX extras",
        }
    }
}

impl Default for SettingsPage {
    fn default() -> Self {
        SettingsPage::General
    }
}

/// Whether the page shown can be reset: General needs the hooks that read and write its options.
pub fn can_reset_page(page: SettingsPage, has_get_general: bool, has_set_general: bool) -> bool {
    match page {
        SettingsPage::General => has_get_general && has_set_general,
        SettingsPage::Audio
        | SettingsPage::Midi
        | SettingsPage::Theme
        | SettingsPage::Link
        | SettingsPage::Extras => true,
        SettingsPage::Files | SettingsPage::Project | SettingsPage::Info => false,
    }
}

/// What the reset leaves as it is (the confirm line and the button's tooltip say it).
///
/// `{0}` in Project / Info is the undo action's key text.
pub fn reset_keeps(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::General => "The language, the layout style, crash reports and update checks stay as they are.",
        SettingsPage::Audio => "The audio device, its sample rate and buffer, and the measured recording latency stay as they are.",
        SettingsPage::Midi => "Your MIDI devices, their settings and your controller links stay as they are.",
        SettingsPage::Theme => "Your saved theme presets stay in the list.",
        SettingsPage::Link => "Whether the Link button shows in the toolbar stays as it is.",
        SettingsPage::Extras => "The same as Recommended. Your automatic color and icon rules stay.",
        SettingsPage::Files => "This page lists your folders: remove one with its Remove button.",
        SettingsPage::Project | SettingsPage::Info => "This page edits the project: {0} undoes a change.",
    }
}

/// The General page's options. Defaults as a fresh profile.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneralOptions {
    pub language: String,
    pub ui_font: String,
    /// Bold text: off, labels, all
    pub bold_text: i32,
    /// Text size, percent of each text role
    pub text_size: i32,
    pub condensed_labels: bool,
    pub ui_scale: i32,
    pub compact_menus: bool,
    pub wave_spectral: bool,
    pub wave_stereo: bool,
    pub note_names: i32,
    pub note_flats: bool,
    pub note_names_every_key: bool,
    pub rack_playhead_column: bool,
    pub rack_steps_channel_colour: bool,
    pub splash: bool,
    pub startup_sound: bool,
    pub scan_at_start: bool,
    pub support_note: bool,
    /// 0 empty, 1 default template, 2 last
    pub startup_project: i32,
    pub new_track_slots: i32,
    pub default_template: String,
    pub menu_entry: bool,
    pub typing_piano: bool,
    pub keep_editors_open: bool,
    pub remember_seek: bool,
    pub layout_style: i32,
    pub als_session_on_playlist: bool,
    pub stretched_clips_loop: bool,
    pub disable_typing_priority: bool,
    pub auto_clips_at_playback: bool,
    pub select_first_channel_with_notes: bool,
    pub monophonic_painting: bool,
    pub alternate_meter_scale: bool,
    pub detach_new_plugins: bool,
    pub auto_select_linked: bool,
    pub hover_values: bool,
    pub edit_patterns_in: i32,
    pub knob_wheel: i32,
    pub mac_menu_bar: i32,
    pub undo_levels: i32,
    pub alternate_undo: bool,
    pub autosave_minutes: i32,
    pub autosave_keep: i32,
    pub ask_unused_recordings: bool,
    pub ask_save_window: bool,
    pub backup_waits_for_quiet: bool,
    pub backup_longest_wait_minutes: i32,
    pub crossfades_in_new_projects: bool,
    pub link_tracks_in_new_projects: bool,
    pub plugin_sandbox: i32,
    pub plugin_substitutes: bool,
    pub sample_accurate_automation: bool,
    pub limit_editors: bool,
    pub crash_reports: i32,
    pub check_updates: bool,
    pub remote_control: bool,
    pub reduced_effects: bool,
    pub ui_animations: bool,
    pub art_motion: bool,
    pub animation_rate: i32,
    pub editors_in_main_window: bool,
    pub gpu_rendering: bool,
    pub plugin_style: i32,
}

impl Default for GeneralOptions {
    fn default() -> Self {
        GeneralOptions {
            language: String::new(),
            ui_font: String::new(),
            bold_text: 0,
            text_size: 100,
            condensed_labels: false,
            ui_scale: 100,
            compact_menus: true,
            wave_spectral: false,
            wave_stereo: false,
            note_names: 0,
            note_flats: false,
            note_names_every_key: false,
            rack_playhead_column: true,
            rack_steps_channel_colour: true,
            splash: true,
            startup_sound: true,
            scan_at_start: true,
            support_note: true,
            startup_project: 1,
            new_track_slots: 10,
            default_template: String::new(),
            menu_entry: false,
            typing_piano: true,
            keep_editors_open: false,
            remember_seek: true,
            layout_style: 0,
            als_session_on_playlist: false,
            stretched_clips_loop: true,
            disable_typing_priority: false,
            auto_clips_at_playback: true,
            select_first_channel_with_notes: false,
            monophonic_painting: false,
            alternate_meter_scale: false,
            detach_new_plugins: false,
            auto_select_linked: true,
            hover_values: false,
            edit_patterns_in: 0,
            knob_wheel: 0,
            mac_menu_bar: 0,
            undo_levels: prefs::DEFAULT_UNDO_LEVELS,
            alternate_undo: true,
            autosave_minutes: prefs::DEFAULT_AUTOSAVE_MINUTES,
            autosave_keep: prefs::DEFAULT_AUTOSAVE_KEEP,
            ask_unused_recordings: true,
            ask_save_window: true,
            backup_waits_for_quiet: true,
            backup_longest_wait_minutes: prefs::DEFAULT_BACKUP_LONGEST_WAIT_MINUTES,
            crossfades_in_new_projects: true,
            link_tracks_in_new_projects: false,
            plugin_sandbox: 0,
            plugin_substitutes: true,
            sample_accurate_automation: true,
            limit_editors: true,
            crash_reports: 0,
            check_updates: true,
            remote_control: false,
            reduced_effects: false,
            ui_animations: true,
            art_motion: true,
            animation_rate: 0,
            editors_in_main_window: false,
            gpu_rendering: true,
            plugin_style: -1,
        }
    }
}

// --- the find bar -------------------------------------------------------------------------------

/// One searchable control of a page (its captions, tooltip and search words joined), with its
/// children in layout order. A matched node's children are not listed again.
#[derive(Clone, Debug, Default)]
pub struct FindNode {
    /// the control's top within its page
    pub y: i32,
    /// what the match shows: the first line of its text
    pub text: String,
    /// everything the search reads, lower-cased by the search
    pub search_text: String,
    pub children: Vec<FindNode>,
}

impl FindNode {
    pub fn leaf(y: i32, text: &str, search_text: &str) -> Self {
        FindNode { y, text: text.to_string(), search_text: search_text.to_string(), children: Vec::new() }
    }

    pub fn with_children(y: i32, text: &str, search_text: &str, children: Vec<FindNode>) -> Self {
        FindNode { y, text: text.to_string(), search_text: search_text.to_string(), children }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub page: usize,
    pub y: i32,
    pub text: String,
}

/// The find bar's state: every match of the query, in page order and top to bottom, and the one shown.
#[derive(Clone, Debug, Default)]
pub struct FindModel {
    pub matches: Vec<Match>,
    /// matches per page
    pub per_page: Vec<usize>,
    /// index into `matches`, -1: none
    pub current: i32,
}

impl FindModel {
    /// Runs `query` over the pages, as the find bar does while typing (`jump`: show the first match).
    pub fn search(&mut self, pages: &[FindNode], query: &str, shown_page: usize, jump: bool) {
        self.matches.clear();
        self.current = -1;
        let query = normalize_query(query);
        let mut per_page = vec![0usize; pages.len()];
        if !query.is_empty() {
            for (p, page) in pages.iter().enumerate() {
                let mut found: Vec<(i32, Match)> = Vec::new();
                collect(page, p, &query, &mut found);
                found.sort_by_key(|f| f.0); // stable
                let mut kept = 0usize;
                let mut last_y = -1000i32;
                for (y, m) in found {
                    if y - last_y < 4 {
                        continue;
                    }
                    last_y = y;
                    self.matches.push(m);
                    kept += 1;
                }
                per_page[p] = kept;
            }
        }
        self.per_page = per_page;
        if !self.matches.is_empty() && jump {
            self.current = 0;
            for (i, m) in self.matches.iter().enumerate() {
                if m.page == shown_page {
                    self.current = i as i32;
                    break;
                }
            }
        }
    }

    /// Shows the match on `page_index` whose text is `caption` (else the first one there).
    pub fn reveal(&mut self, pages: &[FindNode], page_index: usize, caption: &str) -> bool {
        self.search(pages, caption, page_index, false);
        let mut best = -1i32;
        for (i, m) in self.matches.iter().enumerate() {
            if m.page == page_index {
                if m.text.trim() == caption.trim() {
                    best = i as i32;
                    break;
                }
                if best < 0 {
                    best = i as i32;
                }
            }
        }
        if best < 0 {
            return false;
        }
        self.current = best;
        true
    }

    /// Next (1) or previous (-1) match, wrapping.
    pub fn step(&mut self, direction: i32) {
        if self.matches.is_empty() {
            return;
        }
        let n = self.matches.len() as i32;
        self.current = if self.current < 0 {
            if direction > 0 { 0 } else { n - 1 }
        } else {
            ((self.current + direction) % n + n) % n
        };
    }

    pub fn current_match(&self) -> Option<&Match> {
        self.matches.get(usize::try_from(self.current).ok()?)
    }

    /// The count beside the box: empty with no query, "No match", or "3 of 7".
    pub fn count_text(&self, query: &str) -> String {
        if query.trim().is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No match".to_string()
        } else {
            format!("{} of {}", (self.current + 1).max(1), self.matches.len())
        }
    }

    pub fn buttons_enabled(&self) -> bool {
        !self.matches.is_empty()
    }
}

/// The query as the search reads it: trimmed, one space between words, every word lower-cased
/// except the query language's OR / AND / NOT.
pub fn normalize_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|w| if matches!(w, "OR" | "AND" | "NOT") { w.to_string() } else { w.to_ascii_lowercase() })
        .collect::<Vec<_>>()
        .join(" ")
}

fn collect(node: &FindNode, page: usize, query: &str, out: &mut Vec<(i32, Match)>) {
    let text = node.search_text.trim();
    if !text.is_empty() && lynx_platform::search_query::matches(query, &text.to_ascii_lowercase()) {
        let first = node.text.split('\n').next().unwrap_or("").to_string();
        out.push((node.y, Match { page, y: node.y, text: first }));
        return; // (a match's children are not listed again)
    }
    for child in &node.children {
        collect(child, page, query, out);
    }
}

/// The scroll position that puts `y` a third from the top of a `view_height` viewport, or `current`
/// when the row is already in view.
pub fn scroll_to_show(current: i32, y: i32, row_height: i32, view_height: i32) -> i32 {
    if y < current || y + row_height > current + view_height {
        (y - view_height / 3).max(0)
    } else {
        current
    }
}

/// The reset bar's row of buttons is above the dialog's content: the scroll area it leaves.
pub fn reset_bar_scroll_area(content_top: i32, content_bottom: i32, limit: i32) -> dialog_rules::ScrollArea {
    dialog_rules::scroll_area(content_top, content_bottom, limit)
}

/// The combo entry closest to `value` (`GeneralPage::selectNearest`): the first one wins a tie, and
/// an empty list gives 0 (JUCE's `getItemId` out of range).
pub fn nearest_option(ids: &[i32], value: i32) -> i32 {
    let mut best = ids.first().copied().unwrap_or(0);
    for &id in ids {
        if (id - value).abs() < (best - value).abs() {
            best = id;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_have_their_order_and_names() {
        for (i, page) in SettingsPage::ALL.iter().enumerate() {
            assert_eq!(page.index(), i as i32);
            assert_eq!(SettingsPage::from_index(i as i32), Some(*page));
            assert!(!page.name().is_empty());
        }
        assert_eq!(SettingsPage::from_index(-1), None);
        assert_eq!(SettingsPage::from_index(9), None);
        assert_eq!(SettingsPage::General.name(), "General");
        assert_eq!(SettingsPage::Link.name(), "Ableton Link");
        assert_eq!(SettingsPage::Extras.name(), "LYNX extras");
    }

    #[test]
    fn only_the_pages_with_options_reset() {
        for page in SettingsPage::ALL {
            let reset = can_reset_page(page, true, true);
            assert_eq!(reset, !matches!(page, SettingsPage::Files | SettingsPage::Project | SettingsPage::Info));
            assert!(!reset_keeps(page).is_empty());
        }
        // General needs both hooks
        assert!(!can_reset_page(SettingsPage::General, true, false));
        assert!(!can_reset_page(SettingsPage::General, false, true));
        assert!(reset_keeps(SettingsPage::Project).contains("{0}"));
    }

    #[test]
    fn general_options_start_as_fl() {
        let o = GeneralOptions::default();
        assert_eq!(o.text_size, 100);
        assert!(o.compact_menus && o.rack_playhead_column && o.typing_piano);
        assert!(o.splash && o.startup_sound && o.scan_at_start);
        assert_eq!(o.startup_project, 1);
        assert_eq!(o.new_track_slots, 10);
        assert_eq!(o.undo_levels, prefs::DEFAULT_UNDO_LEVELS);
        assert_eq!(o.autosave_minutes, prefs::DEFAULT_AUTOSAVE_MINUTES);
        assert_eq!(o.autosave_keep, prefs::DEFAULT_AUTOSAVE_KEEP);
        assert_eq!(o.backup_longest_wait_minutes, prefs::DEFAULT_BACKUP_LONGEST_WAIT_MINUTES);
        assert!(o.alternate_undo && o.backup_waits_for_quiet && o.check_updates);
        assert_eq!(o.plugin_style, -1);
        assert_eq!(o, GeneralOptions::default());
    }

    fn pages() -> Vec<FindNode> {
        vec![
            FindNode::with_children(
                0,
                "",
                "",
                vec![
                    FindNode::leaf(10, "Kick level", "Kick level"),
                    // a row's caption and its box share a row: one match per row
                    FindNode::leaf(20, "Kick pan", "Kick pan"),
                    FindNode::with_children(100, "Audio settings", "Audio settings", vec![FindNode::leaf(120, "Buffer", "Buffer size")]),
                ],
            ),
            FindNode::with_children(
                0,
                "",
                "",
                vec![FindNode::leaf(30, "Kick tuning", "Kick tuning"), FindNode::leaf(200, "Other", "Other")],
            ),
        ]
    }

    #[test]
    fn find_matches_rows_once_and_counts_per_page() {
        let mut f = FindModel::default();
        f.search(&pages(), "kick", 0, true);
        // Kick level, Kick pan (one row), Kick tuning
        assert_eq!(f.matches.len(), 3);
        assert_eq!(f.per_page, vec![2, 1]);
        assert_eq!(f.current, 0);
        assert!(f.matches.iter().all(|m| m.text.starts_with("Kick")));
        // caption, tooltip and search words are all read
        f.search(&pages(), "buffer", 0, false);
        assert_eq!(f.matches.len(), 1);
        assert_eq!(f.matches[0].text, "Buffer");
        // a parent match hides its children
        f.search(&pages(), "audio", 0, false);
        assert_eq!(f.matches.len(), 1);
        assert_eq!(f.matches[0].text, "Audio settings");
        // no query, no matches
        f.search(&pages(), "  ", 0, true);
        assert!(f.matches.is_empty() && f.current == -1 && f.per_page == vec![0, 0]);
    }

    #[test]
    fn find_jumps_to_the_shown_page_and_steps_around() {
        let mut f = FindModel::default();
        f.search(&pages(), "kick", 1, true); // page 1 shown: its first match
        assert_eq!(f.current, 2);
        f.step(1);
        assert_eq!(f.current, 0); // wraps
        f.step(-1);
        assert_eq!(f.current, 2);
        assert_eq!(f.current_match().unwrap().text, "Kick tuning");
        // reveal: the exact caption on that page, else its first match
        assert!(f.reveal(&pages(), 1, "Kick tuning"));
        assert_eq!(f.current, 0); // the only match of that caption
        assert!(f.reveal(&pages(), 1, "Kick"));
        assert_eq!(f.current, 2);
        assert!(!f.reveal(&pages(), 1, "nothing"));
        assert_eq!(f.current, -1);
    }

    #[test]
    fn query_words_lower_but_keep_the_operators() {
        assert_eq!(normalize_query("  Kick  OR  Snare "), "kick OR snare");
        assert_eq!(normalize_query("NOT Loop"), "NOT loop");
        assert_eq!(normalize_query(""), "");
    }

    #[test]
    fn the_find_bar_count_and_buttons_follow_the_matches() {
        let mut f = FindModel::default();
        assert_eq!(f.count_text(""), "");
        assert!(!f.buttons_enabled());
        f.search(&pages(), "kick", 0, true);
        assert_eq!(f.count_text("kick"), "1 of 3");
        f.step(1);
        assert_eq!(f.count_text("kick"), "2 of 3");
        assert!(f.buttons_enabled());
        f.search(&pages(), "nothing", 0, true);
        assert_eq!(f.count_text("nothing"), "No match");
        assert!(!f.buttons_enabled());
    }

    #[test]
    fn scrolling_puts_a_row_a_third_from_the_top_only_when_needed() {
        assert_eq!(scroll_to_show(0, 100, 20, 300), 0); // in view: no move
        assert_eq!(scroll_to_show(0, 500, 20, 300), 400); // below: a third from the top
        assert_eq!(scroll_to_show(400, 100, 20, 300), 0); // above: at the top
    }

    // SettingsPages.cpp GeneralPage::selectNearest
    #[test]
    fn a_combo_shows_the_entry_nearest_its_value() {
        let ids = [1, 2, 5, 10];
        assert_eq!(nearest_option(&ids, 4), 5);
        assert_eq!(nearest_option(&ids, 8), 10);
        assert_eq!(nearest_option(&ids, -5), 1);
        assert_eq!(nearest_option(&ids, 100), 10);
        // a tie keeps the first entry
        assert_eq!(nearest_option(&[1, 5], 3), 1);
        assert_eq!(nearest_option(&[], 3), 0);
    }
}

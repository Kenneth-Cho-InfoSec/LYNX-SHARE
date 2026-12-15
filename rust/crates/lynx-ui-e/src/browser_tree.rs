//! Port of the Browser tree's non-drawing row decisions from `src/ui/BrowserComponent.cpp`:
//! the row hints, the row navigation (picture lines, left / right), the Current-project section
//! rows and the row menus as data. The JUCE tree, the engine and the callbacks stay the host.

use lynx_core_g::samplerimport;
use lynx_platform::search_query;

use crate::browser_rows::{extension, has_extension, is_audio, Category};

// --- row hints --------------------------------------------------------------------------------

/// The switches `rowHint` reads from the layout / settings. The host computes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowHintContext {
    /// `browserclick::addsOnDoubleClickNow`: the extra is on or the layout is Clip-launch.
    pub double_click_adds: bool,
    /// `mididrop::playlistTakes (clipLaunch)`.
    pub playlist_takes_midi: bool,
    /// The file is under the generator presets' root (`genpresetui::root`).
    pub in_generator_preset_root: bool,
}

/// The hint for a file or folder row (`rowHint`): what the mouse can do with it.
pub fn row_hint(file_name: &str, full_path: &str, folder: bool, expanded: bool, ctx: RowHintContext) -> String {
    if folder {
        let open = if expanded { "Folder: [LMB] close" } else { "Folder: [LMB] open" };
        return format!("{open}  [RMB] menu (collapse all, show in the file manager)");
    }
    if is_audio(file_name) {
        // (issue #323, round 190se: FL's double click only previews; a new channel from it is a LYNX
        // extra, always in Clip-launch)
        if ctx.double_click_adds || has_extension(file_name, &["speech"]) {
            return "Sample: [LMB] preview  [2xLMB] new channel  drag to the Channel Rack or the Playlist  [Enter] into the selected channel  [Shift][Up] / [Shift][Down] swap through the files".to_string();
        }
        return "Sample: [LMB] preview  drag to the Channel Rack or the Playlist  [Enter] into the selected channel  [RMB] Open in a new channel  [Shift][Up] / [Shift][Down] swap through the files".to_string();
    }
    if has_extension(file_name, &["mid", "midi"]) {
        // (issue #287, round 190rc: where else a MIDI file goes, as FL takes it, and the Playlist's LYNX extra)
        if ctx.playlist_takes_midi {
            return "MIDI file: [2xLMB] open it as a project  drag onto the Playlist (a clip), the Channel Rack or the Piano roll to import it".to_string();
        }
        return "MIDI file: [2xLMB] open it as a project  drag onto the Channel Rack or the Piano roll to import it (onto the Playlist: Playlist menu › \"MIDI files dropped on the Playlist become pattern clips\")".to_string();
    }
    if has_extension(file_name, &["lynx", "flp", "als", "flm", "mmp", "mmpz"]) {
        return "Project: [2xLMB] open it".to_string();
    }
    if has_extension(file_name, &["lynxtrack"]) || (has_extension(file_name, &["fst"]) && full_path.to_lowercase().contains("mixer presets")) {
        return "Mixer preset: [2xLMB] load it onto the selected mixer tracks  drag onto a mixer track (onto the empty mixer space: a new track)".to_string();
    }
    if has_extension(file_name, &["fst"]) {
        return "Preset: [2xLMB] new channel with it (FL synth presets)  drag onto a mixer insert: effect preset".to_string();
    }
    if has_extension(file_name, &["lynxpreset"]) && ctx.in_generator_preset_root {
        return "Generator preset: [2xLMB] new channel with it".to_string();
    }
    if has_extension(file_name, &["lynxpreset", "fxp", "fxb", "vstpreset"]) {
        return "Plugin preset: [2xLMB] load it into its plugin (an open plugin window, or the selected channel's plugin)".to_string();
    }
    if has_extension(file_name, &["sfz"]) {
        return "SFZ instrument: [LMB] preview  [2xLMB] new LYNX Soundfont channel (or into the selected one)  drag to the Channel Rack".to_string();
    }
    if has_extension(file_name, &["sf2", "sf3", "sfz"]) {
        return "SoundFont: [LMB] preview its first preset  [2xLMB] new LYNX Soundfont channel (or into the selected one)  drag to the Channel Rack".to_string();
    }
    if samplerimport::handles(&extension(file_name)) {
        return "Sampler instrument (DirectWave, GigaStudio, Kontakt): [2xLMB] new DirectWave channel  [Enter] into the selected DirectWave channel  drag to the Channel Rack".to_string();
    }
    String::new()
}

/// The empty result's text (`nothingFoundText`): Live's "No Results" in Clip-launch, LYNX's
/// sentence elsewhere.
pub fn nothing_found_text(query: &str, clip_launch: bool) -> String {
    if clip_launch {
        "No Results".to_string()
    } else {
        format!("Nothing found for \"{query}\".")
    }
}

/// A generator row's hint (`generatorRowHint`): the Simple layout has no Channel Rack.
pub fn generator_row_hint(simple_layout: bool) -> &'static str {
    if simple_layout {
        "[double-click] add it as a new instrument track, or drag it onto the timeline"
    } else {
        "[double-click] add it as a new channel, or drag it onto the Channel Rack"
    }
}

/// The name a row shows (`rowName`): its label, else the file's name (audio: without the extension).
pub fn row_name(label: &str, file_name: &str, folder: bool) -> String {
    if !label.is_empty() {
        return label.to_string();
    }
    let name = if folder || !is_audio(file_name) {
        file_name
    } else {
        match file_name.rfind('.') {
            Some(dot) => &file_name[..dot],
            None => file_name,
        }
    };
    name.to_string()
}

// --- navigation -------------------------------------------------------------------------------

/// A row as `select` sees it: `thumb_part` is 0 / 1 / 2 on a plugin picture's lines, -1 otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowEntry {
    pub thumb_part: i32,
}

/// The pseudo rows an entry's picture takes (`thumbRowCount`).
pub const THUMB_ROW_COUNT: i32 = 3;

/// The row a selection lands on (`select`'s clamp and picture-line adjustment): stepping down
/// passes a picture's lines, stepping up lands on its entry.
pub fn adjusted_row(rows: &[RowEntry], selected: i32, target: i32) -> i32 {
    if rows.is_empty() {
        return -1;
    }
    let mut row = target.clamp(0, rows.len() as i32 - 1);
    if row >= 0 && rows[row as usize].thumb_part >= 0 {
        let owner = row - rows[row as usize].thumb_part - 1;
        if row > selected && selected >= owner {
            row = (owner + THUMB_ROW_COUNT + 1).min(rows.len() as i32 - 1);
        } else {
            row = owner.max(0);
        }
    }
    row
}

/// A row for the left / right decision (`openSelected`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavRow {
    pub folder: bool,
    pub expanded: bool,
    /// The row's parent in the row list; None for a top-level row (its parent is the root).
    pub parent: Option<usize>,
}

/// What a left / right press does (`openSelected`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenAction {
    None,
    Toggle(usize),
    Select(usize),
}

/// Left / right: close the selected folder (or go to its parent) / open it.
pub fn open_selected(rows: &[NavRow], selected: i32, open: bool) -> OpenAction {
    if selected < 0 || selected as usize >= rows.len() {
        return OpenAction::None;
    }
    let at = selected as usize;
    let n = rows[at];
    if n.folder && n.expanded != open {
        return OpenAction::Toggle(at);
    }
    if !open {
        if let Some(parent) = n.parent {
            if parent < rows.len() {
                return OpenAction::Select(parent);
            }
        }
    }
    OpenAction::None
}

// --- Current project's section rows -----------------------------------------------------------

/// A Current-project section row (`Kind::category`): its section and whether it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CategoryRow {
    pub category: Category,
    pub expanded: bool,
}

/// The row of a project section's header (`categoryRow`), None when not listed.
pub fn category_row(rows: &[CategoryRow], category: Category) -> Option<usize> {
    rows.iter().position(|r| r.category == category)
}

/// Whether a project section is open (`categoryOpen`).
pub fn category_open(rows: &[CategoryRow], category: Category) -> bool {
    category_row(rows, category).is_some_and(|i| rows[i].expanded)
}

/// The section rows `openProjectSections` opens: the wanted ones that are still closed.
pub fn sections_to_open(rows: &[CategoryRow], wanted: &[Category]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| wanted.contains(&r.category) && !r.expanded)
        .map(|(i, _)| i)
        .collect()
}

/// A Current-project row `projectMatches` searches: its section and the label it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectRow<'a> {
    pub category: Category,
    pub label: &'a str,
}

/// The Current-project rows matching a query (`projectMatches`): History is skipped, then
/// `search::matches` on the label (case-insensitive words, AND / OR / NOT, wildcards), in listing
/// order. Returns the row indexes.
pub fn project_matches(query: &str, rows: &[ProjectRow<'_>]) -> Vec<usize> {
    let parsed = search_query::parse(query);
    rows.iter()
        .enumerate()
        .filter(|(_, r)| r.category != Category::History && search_query::matches_query(&parsed, r.label))
        .map(|(i, _)| i)
        .collect()
}

// --- row menus as data ------------------------------------------------------------------------

/// What a row menu entry does. The host runs the real action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    DeleteInitialValue,
    CreateAutomationClip,
    LinkToController,
    PatternMenu,
    SendToSelectedChannel,
    OpenInNewChannel,
    SendToPlaylist,
    EditInAudioEditor,
    ShowItsChannel,
    ShowInFileManager,
    DeleteTake,
    OpenSettings,
    ShowMixerInsert,
    ViewEditor,
    OpenAutomationEditor,
    DeleteAutomation,
}

/// One line of a row menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuLine {
    Header { title: String, label: String },
    Separator,
    Item { label: String, action: MenuAction, enabled: bool },
}

/// The menu a Current-project row shows (`showMenu`'s item branch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemMenuPlan {
    /// A pattern row: select it, then the host's pattern menu.
    Pattern(i32),
    /// Nothing (history).
    None,
    Lines(Vec<MenuLine>),
}

/// What the item row menu reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemMenuState {
    pub missing: bool,
    pub index: i32,
    pub slot: i32,
    pub mixer_track: i32,
    pub history: bool,
    pub initial: bool,
    /// A parameter row (an automation target).
    pub parameter: bool,
    /// The row's channel is an audio clip (the take delete item shows).
    pub audio_clip_channel: bool,
    pub can_load_into_channel: bool,
    pub can_send_to_playlist: bool,
}

fn item(label: &str, action: MenuAction, enabled: bool) -> MenuLine {
    MenuLine::Item { label: label.to_string(), action, enabled }
}

/// The Current-project item's right-click menu as data.
pub fn item_menu(kind: ProjectItemKind, label: &str, detail: &str, st: ItemMenuState) -> ItemMenuPlan {
    if st.parameter {
        return ItemMenuPlan::Lines(vec![
            item("Create automation clip", MenuAction::CreateAutomationClip, true),
            item("Link to controller...", MenuAction::LinkToController, true),
        ]);
    }
    if st.history {
        return ItemMenuPlan::None;
    }
    if st.initial {
        return ItemMenuPlan::Lines(vec![
            MenuLine::Header { title: format!("{label}: {detail}"), label: String::new() },
            item("Delete initial value", MenuAction::DeleteInitialValue, true),
        ]);
    }

    let ok = !st.missing;
    match kind {
        ProjectItemKind::Pattern => ItemMenuPlan::Pattern(st.index),
        ProjectItemKind::Sample => {
            let mut lines = vec![
                MenuLine::Header { title: "Audio file".to_string(), label: label.to_string() },
                item("Send to the selected channel", MenuAction::SendToSelectedChannel, ok && st.can_load_into_channel),
                item("Open in a new channel", MenuAction::OpenInNewChannel, ok),
                item("Send to the Playlist as an audio clip", MenuAction::SendToPlaylist, ok && st.can_send_to_playlist),
                MenuLine::Separator,
                item("Edit in the audio editor...", MenuAction::EditInAudioEditor, ok),
            ];
            if st.index >= 0 {
                lines.push(item("Show its channel", MenuAction::ShowItsChannel, true));
            }
            lines.push(MenuLine::Separator);
            lines.push(item("Show in the file manager", MenuAction::ShowInFileManager, ok));
            if st.audio_clip_channel {
                lines.push(MenuLine::Separator);
                lines.push(item("Delete (its clips and its channel)", MenuAction::DeleteTake, true));
            }
            ItemMenuPlan::Lines(lines)
        }
        ProjectItemKind::Generator => {
            let mut lines = vec![
                MenuLine::Header { title: "Generator".to_string(), label: label.to_string() },
                item("Open settings", MenuAction::OpenSettings, true),
            ];
            if st.mixer_track > 0 {
                lines.push(item("Show its mixer insert", MenuAction::ShowMixerInsert, true));
            }
            ItemMenuPlan::Lines(lines)
        }
        ProjectItemKind::Effect => ItemMenuPlan::Lines(vec![
            MenuLine::Header { title: format!("Effect - {detail}"), label: label.to_string() },
            item("View editor", MenuAction::ViewEditor, true),
            item("Show its mixer insert", MenuAction::ShowMixerInsert, true),
        ]),
        ProjectItemKind::Automation => {
            let mut lines = vec![
                MenuLine::Header { title: "Automation clip".to_string(), label: label.to_string() },
                item("Open the automation editor", MenuAction::OpenAutomationEditor, true),
            ];
            if st.index >= 0 {
                lines.push(MenuLine::Separator);
                lines.push(item("Delete", MenuAction::DeleteAutomation, true));
            }
            ItemMenuPlan::Lines(lines)
        }
    }
}

/// A Current-project item kind (`projectcontents::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectItemKind {
    Pattern,
    Sample,
    Generator,
    Effect,
    Automation,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> RowHintContext {
        RowHintContext::default()
    }

    #[test]
    fn folder_hint_says_open_or_close_and_the_menu() {
        assert_eq!(
            row_hint("Anything", "/x", true, false, ctx()),
            "Folder: [LMB] open  [RMB] menu (collapse all, show in the file manager)"
        );
        assert_eq!(
            row_hint("Anything", "/x", true, true, ctx()),
            "Folder: [LMB] close  [RMB] menu (collapse all, show in the file manager)"
        );
    }

    #[test]
    fn audio_hint_depends_on_double_click_adds_or_speech() {
        let plain = row_hint("kick.wav", "/x/kick.wav", false, false, ctx());
        assert!(plain.starts_with("Sample: [LMB] preview  drag"));
        assert!(plain.contains("[RMB] Open in a new channel"));
        let adds = RowHintContext { double_click_adds: true, ..ctx() };
        let loud = row_hint("kick.wav", "/x/kick.wav", false, false, adds);
        assert!(loud.starts_with("Sample: [LMB] preview  [2xLMB] new channel"));
        assert!(!loud.contains("[RMB] Open in a new channel"));
        // speech always offers the new channel, as the C++
        assert!(row_hint("voice.speech", "/x/voice.speech", false, false, ctx()).contains("[2xLMB] new channel"));
    }

    #[test]
    fn midi_hint_follows_where_the_playlist_takes_it() {
        let no = row_hint("song.mid", "/x/song.mid", false, false, ctx());
        assert!(no.contains("drag onto the Channel Rack or the Piano roll"));
        assert!(no.contains("Playlist menu"));
        let yes = RowHintContext { playlist_takes_midi: true, ..ctx() };
        assert_eq!(
            row_hint("song.MIDI", "/x/song.MIDI", false, false, yes),
            "MIDI file: [2xLMB] open it as a project  drag onto the Playlist (a clip), the Channel Rack or the Piano roll to import it"
        );
    }

    #[test]
    fn file_hints_go_project_mixer_preset_generator_preset_plugin_sfz_soundfont_sampler() {
        assert_eq!(row_hint("p.lynx", "/x/p.lynx", false, false, ctx()), "Project: [2xLMB] open it");
        assert_eq!(row_hint("p.flp", "/x/p.flp", false, false, ctx()), "Project: [2xLMB] open it");
        // a .fst under "Mixer presets" is a mixer preset; elsewhere it is a synth preset
        assert!(row_hint("m.fst", "/Data/Mixer presets/m.fst", false, false, ctx()).starts_with("Mixer preset:"));
        assert!(row_hint("m.lynxtrack", "/x/m.lynxtrack", false, false, ctx()).starts_with("Mixer preset:"));
        assert!(row_hint("m.fst", "/x/m.fst", false, false, ctx()).starts_with("Preset:"));
        // a generator preset only under its root
        assert_eq!(
            row_hint("g.lynxpreset", "/Presets/Generator/g.lynxpreset", false, false, ctx()),
            "Plugin preset: [2xLMB] load it into its plugin (an open plugin window, or the selected channel's plugin)"
        );
        let generator = RowHintContext { in_generator_preset_root: true, ..ctx() };
        assert_eq!(
            row_hint("g.lynxpreset", "/Presets/Generator/g.lynxpreset", false, false, generator),
            "Generator preset: [2xLMB] new channel with it"
        );
        assert!(row_hint("p.fxp", "/x/p.fxp", false, false, ctx()).starts_with("Plugin preset:"));
        // sfz is its own instrument hint; sf2 / sf3 are SoundFonts
        assert!(row_hint("s.sfz", "/x/s.sfz", false, false, ctx()).starts_with("SFZ instrument:"));
        assert!(row_hint("s.sf2", "/x/s.sf2", false, false, ctx()).starts_with("SoundFont:"));
        assert!(row_hint("s.sf3", "/x/s.sf3", false, false, ctx()).starts_with("SoundFont:"));
        // DirectWave / GigaStudio / Kontakt instruments
        assert!(row_hint("i.dwp", "/x/i.dwp", false, false, ctx()).starts_with("Sampler instrument"));
        assert!(row_hint("i.nki", "/x/i.nki", false, false, ctx()).starts_with("Sampler instrument"));
        // an audio extension wins over a preset-looking one
        assert!(row_hint("weird.nki.wav", "/x/weird.nki.wav", false, false, ctx()).starts_with("Sample:"));
        assert_eq!(row_hint("notes.txt", "/x/notes.txt", false, false, ctx()), "");
    }

    #[test]
    fn empty_text_and_generator_hint() {
        assert_eq!(nothing_found_text("kick", true), "No Results");
        assert_eq!(nothing_found_text("kick", false), "Nothing found for \"kick\".");
        assert_eq!(
            generator_row_hint(true),
            "[double-click] add it as a new instrument track, or drag it onto the timeline"
        );
        assert_eq!(
            generator_row_hint(false),
            "[double-click] add it as a new channel, or drag it onto the Channel Rack"
        );
    }

    #[test]
    fn row_name_prefers_the_label_then_the_file_name() {
        assert_eq!(row_name("Kick", "kick.wav", false), "Kick");
        assert_eq!(row_name("", "kick.wav", false), "kick");
        assert_eq!(row_name("", "kick.wav", true), "kick.wav");
        assert_eq!(row_name("", "song.mid", false), "song.mid");
        assert_eq!(row_name("", "noextension", false), "noextension");
    }

    #[test]
    fn stepping_skips_a_pictures_lines_and_lands_on_its_entry() {
        let rows = [
            RowEntry { thumb_part: -1 }, // 0 entry
            RowEntry { thumb_part: 0 },  // 1 its picture
            RowEntry { thumb_part: 1 },
            RowEntry { thumb_part: 2 },
            RowEntry { thumb_part: -1 }, // 4 next row
        ];
        // down from the entry passes the three lines
        assert_eq!(adjusted_row(&rows, 0, 1), 4);
        assert_eq!(adjusted_row(&rows, 0, 3), 4);
        // up from below lands on the entry
        assert_eq!(adjusted_row(&rows, 4, 2), 0);
        assert_eq!(adjusted_row(&rows, 4, 3), 0);
        // a normal row is untouched
        assert_eq!(adjusted_row(&rows, 0, 4), 4);
        // clamped to the list, and an empty list has no row
        assert_eq!(adjusted_row(&rows, 0, 99), 4);
        assert_eq!(adjusted_row(&rows, 4, -2), 0);
        assert_eq!(adjusted_row(&[], 0, 0), -1);
    }

    #[test]
    fn left_right_toggles_a_folder_then_selects_its_parent() {
        let rows = [
            NavRow { folder: true, expanded: false, parent: None }, // 0 top folder
            NavRow { folder: true, expanded: true, parent: Some(0) }, // 1 open subfolder
            NavRow { folder: false, expanded: false, parent: Some(1) }, // 2 file
        ];
        assert_eq!(open_selected(&rows, 0, true), OpenAction::Toggle(0));
        // already open to the asked state: right does nothing; left closes it first
        assert_eq!(open_selected(&rows, 1, true), OpenAction::None);
        assert_eq!(open_selected(&rows, 1, false), OpenAction::Toggle(1));
        // once it is closed, left goes to its parent
        let closed = [rows[0], NavRow { folder: true, expanded: false, parent: Some(0) }, rows[2]];
        assert_eq!(open_selected(&closed, 1, false), OpenAction::Select(0));
        // a file's left selects its folder
        assert_eq!(open_selected(&rows, 2, false), OpenAction::Select(1));
        // a top-level row has the root as its parent: nothing to select
        assert_eq!(open_selected(&rows, 0, false), OpenAction::None);
        assert_eq!(open_selected(&rows, -1, true), OpenAction::None);
        assert_eq!(open_selected(&rows, 9, true), OpenAction::None);
    }

    #[test]
    fn project_section_rows_open_once() {
        let rows = [
            CategoryRow { category: Category::History, expanded: true },
            CategoryRow { category: Category::Patterns, expanded: false },
            CategoryRow { category: Category::Samples, expanded: false },
        ];
        assert_eq!(category_row(&rows, Category::Patterns), Some(1));
        assert_eq!(category_row(&rows, Category::Effects), None);
        assert!(category_open(&rows, Category::History));
        assert!(!category_open(&rows, Category::Samples));
        assert!(!category_open(&rows, Category::Effects));
        assert_eq!(
            sections_to_open(&rows, &[Category::Patterns, Category::History, Category::Samples]),
            vec![1, 2]
        );
        assert!(sections_to_open(&rows, &[]).is_empty());
    }

    #[test]
    fn item_menus_follow_the_cpp_branches() {
        // history: no menu
        assert_eq!(item_menu(ProjectItemKind::Sample, "s", "", ItemMenuState { history: true, ..Default::default() }), ItemMenuPlan::None);
        // a pattern is selected and handed to the host's pattern menu
        assert_eq!(item_menu(ProjectItemKind::Pattern, "p", "", ItemMenuState { index: 3, ..Default::default() }), ItemMenuPlan::Pattern(3));
        // a parameter row
        assert_eq!(
            item_menu(ProjectItemKind::Effect, "e", "", ItemMenuState { parameter: true, ..Default::default() }),
            ItemMenuPlan::Lines(vec![
                item("Create automation clip", MenuAction::CreateAutomationClip, true),
                item("Link to controller...", MenuAction::LinkToController, true),
            ])
        );
        // an initialized control
        assert_eq!(
            item_menu(ProjectItemKind::Automation, "Cutoff", "50%", ItemMenuState { initial: true, ..Default::default() }),
            ItemMenuPlan::Lines(vec![
                MenuLine::Header { title: "Cutoff: 50%".to_string(), label: String::new() },
                item("Delete initial value", MenuAction::DeleteInitialValue, true),
            ])
        );

        // a sample with a channel and a Playlist target
        let sample = item_menu(
            ProjectItemKind::Sample,
            "kick.wav",
            "",
            ItemMenuState { index: 2, can_load_into_channel: true, can_send_to_playlist: true, ..Default::default() },
        );
        let ItemMenuPlan::Lines(lines) = sample else { panic!("sample lines") };
        assert_eq!(lines[0], MenuLine::Header { title: "Audio file".to_string(), label: "kick.wav".to_string() });
        assert_eq!(lines[1], item("Send to the selected channel", MenuAction::SendToSelectedChannel, true));
        assert_eq!(lines[3], item("Send to the Playlist as an audio clip", MenuAction::SendToPlaylist, true));
        assert!(lines.contains(&item("Show its channel", MenuAction::ShowItsChannel, true)));
        assert!(!lines.contains(&item("Delete (its clips and its channel)", MenuAction::DeleteTake, true)));

        // a missing file disables the file actions, no channel row without an index, an audio clip take can be deleted
        let missing = item_menu(
            ProjectItemKind::Sample,
            "gone.wav",
            "",
            ItemMenuState { missing: true, index: -1, audio_clip_channel: true, ..Default::default() },
        );
        let ItemMenuPlan::Lines(lines) = missing else { panic!("missing lines") };
        assert_eq!(lines[1], item("Send to the selected channel", MenuAction::SendToSelectedChannel, false));
        assert_eq!(lines[2], item("Open in a new channel", MenuAction::OpenInNewChannel, false));
        assert!(!lines.iter().any(|l| matches!(l, MenuLine::Item { action: MenuAction::ShowItsChannel, .. })));
        assert!(lines.contains(&item("Delete (its clips and its channel)", MenuAction::DeleteTake, true)));

        // a generator's mixer insert only when it has one
        let no_insert = item_menu(ProjectItemKind::Generator, "Synth", "", ItemMenuState { mixer_track: 0, ..Default::default() });
        let ItemMenuPlan::Lines(lines) = no_insert else { panic!("generator lines") };
        assert!(!lines.iter().any(|l| matches!(l, MenuLine::Item { action: MenuAction::ShowMixerInsert, .. })));
        let insert = item_menu(ProjectItemKind::Generator, "Synth", "", ItemMenuState { mixer_track: 4, ..Default::default() });
        let ItemMenuPlan::Lines(lines) = insert else { panic!("generator lines") };
        assert!(lines.contains(&item("Show its mixer insert", MenuAction::ShowMixerInsert, true)));

        // an effect's header has its detail; it always offers the editor and the insert
        let effect = item_menu(ProjectItemKind::Effect, "Reverb", "Insert 2", ItemMenuState { mixer_track: 2, slot: 1, ..Default::default() });
        let ItemMenuPlan::Lines(lines) = effect else { panic!("effect lines") };
        assert_eq!(lines[0], MenuLine::Header { title: "Effect - Insert 2".to_string(), label: "Reverb".to_string() });
        assert_eq!(lines[1], item("View editor", MenuAction::ViewEditor, true));

        // an automation clip's delete only with a valid index
        let auto = item_menu(ProjectItemKind::Automation, "Filter", "", ItemMenuState { index: 0, ..Default::default() });
        let ItemMenuPlan::Lines(lines) = auto else { panic!("automation lines") };
        assert!(lines.contains(&item("Delete", MenuAction::DeleteAutomation, true)));
        let no_index = item_menu(ProjectItemKind::Automation, "Filter", "", ItemMenuState { index: -1, ..Default::default() });
        let ItemMenuPlan::Lines(lines) = no_index else { panic!("automation lines") };
        assert!(!lines.iter().any(|l| matches!(l, MenuLine::Item { action: MenuAction::DeleteAutomation, .. })));
    }

    // BrowserComponent.cpp: FileTree::projectMatches (PROJECT tab search)
    #[test]
    fn project_search_matches_the_labels_with_the_search_query() {
        let rows = [
            ProjectRow { category: Category::Patterns, label: "Kick pattern" },
            ProjectRow { category: Category::Generators, label: "Bass synth" },
            ProjectRow { category: Category::Samples, label: "kick 01.wav" },
            ProjectRow { category: Category::Effects, label: "Reverb" },
        ];
        // no query: every row (search::matches with no term is true)
        assert_eq!(project_matches("", &rows), vec![0, 1, 2, 3]);
        // case-insensitive substring
        assert_eq!(project_matches("KICK", &rows), vec![0, 2]);
        // words are AND-ed, OR splits groups, NOT / - exclude, wildcards
        assert_eq!(project_matches("kick pattern", &rows), vec![0]);
        assert_eq!(project_matches("reverb OR bass", &rows), vec![1, 3]);
        assert_eq!(project_matches("kick NOT pattern", &rows), vec![2]);
        assert_eq!(project_matches("kick -pattern", &rows), vec![2]);
        assert_eq!(project_matches("kick*.wav", &rows), vec![2]);
        assert_eq!(project_matches("nope", &rows), Vec::<usize>::new());
    }

    #[test]
    fn project_search_skips_history_and_keeps_the_listing_order() {
        let rows = [
            ProjectRow { category: Category::History, label: "Kick undo" },
            ProjectRow { category: Category::Samples, label: "Kick" },
            ProjectRow { category: Category::Patterns, label: "Kick" },
            ProjectRow { category: Category::History, label: "Kick again" },
        ];
        // History's rows are never listed, and duplicate labels in other sections both stay
        assert_eq!(project_matches("kick", &rows), vec![1, 2]);
        assert_eq!(project_matches("", &rows), vec![1, 2]);
    }
}

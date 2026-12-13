//! Port of the Browser's dialog contents as data (`src/ui/BrowserComponent.cpp`'s folders panel and
//! `src/ui/BrowserQol190qi.inc`'s "Hide folders named" / file types): titles, notes, the editor's default text and the
//! buttons. The host makes the `juce::AlertWindow` / tool window and the widgets.

use super::view::{self, TypeGroup};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogSpec {
    pub title: String,
    pub message: String,
    /// (field name, default text) of a text editor.
    pub editor: Option<(String, String)>,
    pub buttons: Vec<String>,
}

/// "Hide folders named": the names joined with commas, as `parse_folder_names` reads them back.
pub fn hidden_folder_names_dialog(names: &[String]) -> DialogSpec {
    DialogSpec {
        title: "Hide folders named".into(),
        message: "Folders with these names are left out of this Browser's lists and searches (nothing is deleted). \
                  Separate names with commas; * stands for any text: Backup, old*, *_bak"
            .into(),
        editor: Some(("names".into(), view::join_folder_names(names))),
        buttons: vec!["OK".into(), "Cancel".into()],
    }
}

/// The folders window's title (the Sample browser has its own wording).
pub fn folders_dialog_title(sample_browser: bool) -> &'static str {
    if sample_browser { "Sample browser folders" } else { "Browser folders" }
}

/// The folders window's title line and note; `filter_name` is empty under "All files".
pub fn folders_panel_text(sample_browser: bool, filter_name: &str, entries: usize, shown: usize) -> (String, String, bool) {
    let title = if sample_browser {
        "Folders shown in the Sample browser".to_string()
    } else {
        "Folders shown in the Browser".to_string()
    };
    let mut note = "Untick what you don't use: it leaves this Browser and its searches. Nothing is deleted.".to_string();
    if !filter_name.is_empty() {
        note += &format!("\nListing \"{filter_name}\": folders with nothing of that kind are left out of the tree.");
    }
    (title, note, shown < entries)
}

/// The file types window's title.
pub fn file_types_dialog_title(sample_browser: bool) -> &'static str {
    if sample_browser { "Sample browser file types" } else { "Browser file types" }
}

/// One file type group with whether each extension is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRow {
    pub name: &'static str,
    pub extension: String,
    pub chosen: bool,
}

/// The rows of the file types window (none chosen = every type).
pub fn file_types_rows(groups: &[TypeGroup], chosen: &std::collections::BTreeSet<String>) -> Vec<TypeRow> {
    let mut out = Vec::new();
    for g in groups {
        for e in &g.extensions {
            out.push(TypeRow { name: g.name, extension: e.clone(), chosen: chosen.is_empty() || chosen.contains(e) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn hidden_folder_names_come_back_as_they_go_in() {
        let names = vec!["Backup".to_string(), "old*".to_string()];
        let d = hidden_folder_names_dialog(&names);
        assert_eq!(d.title, "Hide folders named");
        assert_eq!(d.editor, Some(("names".into(), "Backup, old*".into())));
        assert_eq!(view::parse_folder_names(&d.editor.unwrap().1), names);
        assert_eq!(d.buttons, vec!["OK", "Cancel"]);
        assert!(d.message.contains("* stands for any text"));
    }

    #[test]
    fn folders_panel_text_follows_the_filter_and_the_ticks() {
        assert_eq!(folders_dialog_title(false), "Browser folders");
        assert_eq!(folders_dialog_title(true), "Sample browser folders");
        let (title, note, enable_show_all) = folders_panel_text(false, "", 3, 3);
        assert_eq!(title, "Folders shown in the Browser");
        assert!(!note.contains("Listing"));
        assert!(!enable_show_all);
        let (_, note, enable_show_all) = folders_panel_text(true, "Audio files only", 4, 2);
        assert!(note.contains("Listing \"Audio files only\""));
        assert!(enable_show_all);
    }

    #[test]
    fn file_type_rows_show_the_chosen() {
        let groups = view::type_groups();
        let rows = file_types_rows(&groups, &BTreeSet::new());
        assert!(rows.iter().all(|r| r.chosen));
        assert!(rows.iter().any(|r| r.name == "MIDI" && r.extension == "mid"));
        let chosen: BTreeSet<String> = ["wav".to_string()].into();
        let rows = file_types_rows(&groups, &chosen);
        assert!(rows.iter().any(|r| r.extension == "wav" && r.chosen));
        assert!(rows.iter().any(|r| r.extension == "mid" && !r.chosen));
        assert_eq!(file_types_dialog_title(true), "Sample browser file types");
    }
}

//! Port of the Browser's drag-and-drop decisions from `src/ui/BrowserComponent.cpp`: what a drag
//! description carries (a file, a pattern, a generator or an effect), the folder an outside file
//! drop lands in, and whether the Browser takes the dragged files. The JUCE drag machinery and the
//! engine calls stay in the host.

use crate::browser_rows::is_listed;

/// The prefixes the Browser starts its drags with (`BrowserComponent::*DragDescription`).
pub const FILE_DRAG: &str = "lynx-arquivo";
pub const PATTERN_DRAG: &str = "lynx-pattern";
pub const GENERATOR_DRAG: &str = "lynx-plugin-generator";
pub const EFFECT_DRAG: &str = "lynx-plugin-effect";

/// `isBrowserDrag`: a file drag, with or without its path.
pub fn is_browser_drag(text: &str) -> bool {
    text == FILE_DRAG || text.starts_with("lynx-arquivo|")
}

/// `draggedFile`: the file after the bar, none for another drag.
pub fn dragged_file(text: &str) -> Option<&str> {
    text.strip_prefix("lynx-arquivo|")
}

/// JUCE's `String::getIntValue`: an optional sign and the leading digits, else 0.
fn int_value(s: &str) -> i32 {
    let s = s.trim_start();
    let (negative, rest) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let value: i64 = digits.parse().unwrap_or(0).min(i32::MAX as i64);
    if negative {
        (-value) as i32
    } else {
        value as i32
    }
}

/// `draggedPattern`: the pattern index, -1 for another drag.
pub fn dragged_pattern(text: &str) -> i32 {
    match text.strip_prefix("lynx-pattern|") {
        Some(rest) => int_value(rest),
        None => -1,
    }
}

/// The plugin a drag carries right now (one drag at a time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DraggedPlugin {
    pub generator: bool,
    pub effect: bool,
}

/// `isGeneratorDrag`: the generator prefix and a generator is held.
pub fn is_generator_drag(text: &str, plugin: DraggedPlugin) -> bool {
    text.starts_with("lynx-plugin-generator|") && plugin.generator
}

/// `isEffectDrag`: the effect prefix and an effect is held.
pub fn is_effect_drag(text: &str, plugin: DraggedPlugin) -> bool {
    text.starts_with("lynx-plugin-effect|") && plugin.effect
}

/// `draggedGenerator`: the dragged generator's label.
pub fn dragged_generator<'a>(text: &'a str, plugin: DraggedPlugin) -> Option<&'a str> {
    if is_generator_drag(text, plugin) {
        text.strip_prefix("lynx-plugin-generator|")
    } else {
        None
    }
}

/// `draggedEffect`: the dragged effect's label.
pub fn dragged_effect<'a>(text: &'a str, plugin: DraggedPlugin) -> Option<&'a str> {
    if is_effect_drag(text, plugin) {
        text.strip_prefix("lynx-plugin-effect|")
    } else {
        None
    }
}

// --- files dragged in from the system (issue #12) ---------------------------------------------

/// A file the system drags in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncomingFile<'a> {
    pub name: &'a str,
    pub exists_as_file: bool,
}

/// `isInterestedInFileDrag`: a listed file, never in flat (search results) mode.
pub fn interested_in_file_drag(flat: bool, files: &[IncomingFile<'_>]) -> bool {
    !flat && files.iter().any(|f| f.exists_as_file && is_listed(f.name))
}

/// A row as the drop hit-test sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropNode {
    /// A file row; `parent` is its folder's row when the tree has one.
    File { parent: Option<usize> },
    FsFolder { directory: bool },
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropRow {
    /// The line of a plugin picture (0 / 1 / 2), -1 for a real row.
    pub thumb_part: i32,
    pub node: DropNode,
}

/// `rowAt`: the row at a y, a picture's line giving its entry, none off the list.
pub fn row_at(rows: &[DropRow], y: i32, row_height: i32) -> Option<usize> {
    if y < 0 || row_height <= 0 {
        return None;
    }
    let row = (y / row_height) as usize;
    let r = rows.get(row)?;
    if r.thumb_part >= 0 {
        Some(((row as i32) - r.thumb_part - 1).max(0) as usize)
    } else {
        Some(row)
    }
}

/// `dropFolderRow`: the folder row a drop at y lands in (a folder on disk, or a file's own folder),
/// none when there is nowhere to copy to.
pub fn drop_folder_row(rows: &[DropRow], y: i32, row_height: i32) -> Option<usize> {
    let row = row_at(rows, y, row_height)?;
    match rows[row].node {
        DropNode::File { parent } => {
            let parent = parent?;
            match rows.get(parent)?.node {
                DropNode::FsFolder { directory: true } => Some(parent),
                _ => None,
            }
        }
        DropNode::FsFolder { directory: true } => Some(row),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(thumb_part: i32, node: DropNode) -> DropRow {
        DropRow { thumb_part, node }
    }

    #[test]
    fn drag_descriptions_carry_their_payload() {
        assert!(is_browser_drag(FILE_DRAG));
        assert!(is_browser_drag("lynx-arquivo|/s/kick.wav"));
        assert!(!is_browser_drag("lynx-arquivo2|/s/kick.wav"));
        assert!(!is_browser_drag("lynx-pattern|3"));
        assert_eq!(dragged_file("lynx-arquivo|/s/kick.wav"), Some("/s/kick.wav"));
        assert_eq!(dragged_file(FILE_DRAG), None);
        assert_eq!(dragged_file("lynx-pattern|3"), None);

        assert_eq!(dragged_pattern("lynx-pattern|3"), 3);
        assert_eq!(dragged_pattern("lynx-pattern| 12 rest"), 12);
        assert_eq!(dragged_pattern("lynx-pattern|-4"), -4);
        assert_eq!(dragged_pattern("lynx-pattern|"), 0); // JUCE's getIntValue
        assert_eq!(dragged_pattern("lynx-pattern|x"), 0);
        assert_eq!(dragged_pattern("lynx-arquivo|/s/kick.wav"), -1);

        let none = DraggedPlugin::default();
        let generator = DraggedPlugin { generator: true, effect: false };
        let effect = DraggedPlugin { generator: false, effect: true };
        assert!(!is_generator_drag("lynx-plugin-generator|Synth", none));
        assert!(is_generator_drag("lynx-plugin-generator|Synth", generator));
        assert!(!is_effect_drag("lynx-plugin-generator|Synth", generator));
        assert_eq!(dragged_generator("lynx-plugin-generator|Synth", generator), Some("Synth"));
        assert_eq!(dragged_generator("lynx-plugin-generator|Synth", none), None);
        assert_eq!(dragged_effect("lynx-plugin-effect|Reverb", effect), Some("Reverb"));
        assert_eq!(dragged_effect("lynx-plugin-effect|Reverb", generator), None);
    }

    #[test]
    fn outside_files_are_taken_only_when_listed_and_not_flat() {
        let files = [IncomingFile { name: "kick.wav", exists_as_file: true }];
        assert!(interested_in_file_drag(false, &files));
        assert!(!interested_in_file_drag(true, &files));
        assert!(!interested_in_file_drag(false, &[IncomingFile { name: "notes.txt", exists_as_file: true }]));
        assert!(!interested_in_file_drag(false, &[IncomingFile { name: "kick.wav", exists_as_file: false }]));
        assert!(!interested_in_file_drag(false, &[]));
        // one listed file among others is enough
        let mixed = [
            IncomingFile { name: "notes.txt", exists_as_file: true },
            IncomingFile { name: "song.mid", exists_as_file: true },
        ];
        assert!(interested_in_file_drag(false, &mixed));
    }

    #[test]
    fn a_drop_row_is_its_pictures_entry() {
        let rows = [
            row(-1, DropNode::FsFolder { directory: true }), // 0
            row(0, DropNode::Other),                          // 1 picture line 0
            row(1, DropNode::Other),                          // 2 picture line 1
            row(2, DropNode::Other),                          // 3 picture line 2
            row(-1, DropNode::FsFolder { directory: true }), // 4
        ];
        assert_eq!(row_at(&rows, 0, 10), Some(0));
        // a picture's line is its entry: row0's picture (owner = row - part - 1)
        assert_eq!(row_at(&rows, 15, 10), Some(0));
        assert_eq!(row_at(&rows, 25, 10), Some(0));
        assert_eq!(row_at(&rows, 35, 10), Some(0));
        assert_eq!(row_at(&rows, 45, 10), Some(4));
        assert_eq!(row_at(&rows, -1, 10), None);
        assert_eq!(row_at(&rows, 100, 10), None);
        assert_eq!(row_at(&rows, 5, 0), None);
    }

    #[test]
    fn a_drop_lands_on_a_folder_or_a_files_folder() {
        let rows = [
            row(-1, DropNode::FsFolder { directory: true }),   // 0 /lib
            row(-1, DropNode::File { parent: Some(0) }),        // 1 /lib/kick.wav
            row(-1, DropNode::FsFolder { directory: false }),   // 2 a virtual group
            row(-1, DropNode::File { parent: Some(2) }),        // 3 under it
            row(-1, DropNode::Other),                           // 4
            row(-1, DropNode::File { parent: None }),           // 5 no folder
            row(-1, DropNode::File { parent: Some(4) }),        // 6 a parent that is not a folder
        ];
        assert_eq!(drop_folder_row(&rows, 5, 10), Some(0));
        assert_eq!(drop_folder_row(&rows, 15, 10), Some(0));
        assert_eq!(drop_folder_row(&rows, 25, 10), None);
        assert_eq!(drop_folder_row(&rows, 35, 10), None);
        assert_eq!(drop_folder_row(&rows, 45, 10), None);
        assert_eq!(drop_folder_row(&rows, 55, 10), None);
        assert_eq!(drop_folder_row(&rows, 65, 10), None);
        assert_eq!(drop_folder_row(&rows, 500, 10), None);
    }
}

//! Port of the pure logic of `src/ui/EditorTools.{h,cpp}`: the edit tools and their metadata, the tool
//! strip's order and stepping, the global grid options (with the editors' "Follow global" choice) and the
//! quick-zoom menu's items.
//!
//! Drawing the tool icons and cursors, the JUCE components, the hint bar and the note inspector stay
//! host glue. `EditTool` is the one `src/core/EditorGestures.h` defines, ported in
//! `lynx_platform::ruler_gestures`.

use lynx_core::song::meter::PPQ;
use lynx_platform::ruler_gestures::EditTool;

/// FL's step sequencer: four steps to a beat.
pub const STEPS_PER_BEAT: i32 = 4;
/// Ticks in one step-sequencer step.
pub const TICKS_PER_STEP: i32 = PPQ as i32 / STEPS_PER_BEAT;

// --- edit tools ------------------------------------------------------------------------------

/// One tool in the strip: its name and description (English; the UI translates them) and its
/// single-key shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditToolInfo {
    pub tool: EditTool,
    pub name: &'static str,
    pub description: &'static str,
    pub key: char,
}

/// Every tool, in FL's order (`editTools`).
pub fn edit_tools() -> &'static [EditToolInfo] {
    &[
        EditToolInfo {
            tool: EditTool::Pencil,
            name: "Draw",
            description: "Click adds, drag moves, drag an edge resizes",
            key: 'P',
        },
        EditToolInfo {
            tool: EditTool::Brush,
            name: "Paint",
            description: "Drag to paint a run of notes or clips",
            key: 'B',
        },
        EditToolInfo {
            tool: EditTool::DrumPaint,
            name: "Paint drum sequencer",
            description: "Drag to paint one short hit per grid cell, on whatever key is under the mouse",
            key: 'N',
        },
        EditToolInfo {
            tool: EditTool::Eraser,
            name: "Delete",
            description: "Click or drag to delete",
            key: 'D',
        },
        EditToolInfo {
            tool: EditTool::Mute,
            name: "Mute",
            description: "Click or drag to mute or unmute",
            key: 'T',
        },
        EditToolInfo {
            tool: EditTool::Knife,
            name: "Slice",
            description: "Drag a line to cut; a click cuts at the cursor",
            key: 'C',
        },
        EditToolInfo {
            tool: EditTool::Lasso,
            name: "Select",
            description: "Click or drag to select (Shift adds)",
            key: 'E',
        },
        EditToolInfo {
            tool: EditTool::Zoom,
            name: "Zoom",
            description: "Click zooms in, drag a range to zoom to it; right-click zooms out",
            key: 'Z',
        },
        EditToolInfo {
            tool: EditTool::Listen,
            name: "Playback",
            description: "Click or drag to hear what is under the cursor",
            key: 'Y',
        },
        EditToolInfo {
            tool: EditTool::Slip,
            name: "Slip",
            description: "Drag inside a clip to move its content under it",
            key: 'S',
        },
    ]
}

/// The tool's key-map name (`"pencil"`, `"drumPaint"`…): the editors' actions are
/// `"pianoRoll.tool.<id>"` / `"playlist.tool.<id>"`.
pub fn edit_tool_id(tool: EditTool) -> &'static str {
    match tool {
        EditTool::Pencil => "pencil",
        EditTool::Brush => "brush",
        EditTool::DrumPaint => "drumPaint",
        EditTool::Eraser => "eraser",
        EditTool::Mute => "mute",
        EditTool::Knife => "knife",
        EditTool::Lasso => "lasso",
        EditTool::Zoom => "zoom",
        EditTool::Listen => "listen",
        EditTool::Slip => "slip",
    }
}

/// The tool's entry (the first one for a tool the strip does not know, as the C++ does).
pub fn edit_tool_info(tool: EditTool) -> &'static EditToolInfo {
    edit_tools().iter().find(|t| t.tool == tool).unwrap_or(&edit_tools()[0])
}

/// The strip's well a tool sits in: drawing (0), changing (1), looking (2).
pub fn tool_group(tool: EditTool) -> usize {
    match tool {
        EditTool::Pencil | EditTool::Brush | EditTool::DrumPaint => 0,
        EditTool::Eraser | EditTool::Mute | EditTool::Knife | EditTool::Slip => 1,
        _ => 2,
    }
}

/// The gap between two wells, in pixels.
pub const TOOL_GROUP_GAP: i32 = 6;

/// The tools of one strip, in their order, and the one in use. The Playlist includes Slip, the Piano
/// Roll the drum brush.
#[derive(Clone, Debug)]
pub struct ToolStrip {
    tool: EditTool,
    tools: Vec<EditTool>,
    fl_playlist_look: bool,
}

impl ToolStrip {
    pub fn new(include_slip: bool) -> Self {
        let mut tools = Vec::new();
        for group in 0..3 {
            for info in edit_tools() {
                if (info.tool == EditTool::Slip && !include_slip)
                    || (info.tool == EditTool::DrumPaint && include_slip)
                {
                    continue;
                }
                if tool_group(info.tool) == group {
                    tools.push(info.tool);
                }
            }
        }
        Self { tool: EditTool::Pencil, tools, fl_playlist_look: false }
    }

    pub fn tool(&self) -> EditTool {
        self.tool
    }

    pub fn tools(&self) -> &[EditTool] {
        &self.tools
    }

    /// Picks a tool in the strip. False (and nothing changes) when it is not there.
    pub fn set_tool(&mut self, tool: EditTool) -> bool {
        if self.tools.contains(&tool) {
            self.tool = tool;
            true
        } else {
            false
        }
    }

    /// One tool to the right (`1`) or left (`-1`), stopping at the ends. Returns the tool it moved to,
    /// or `None` when it did not move.
    pub fn step(&mut self, direction: i32) -> Option<EditTool> {
        if self.tools.is_empty() || direction == 0 {
            return None;
        }
        let at = self.tools.iter().position(|t| *t == self.tool).unwrap_or(self.tools.len()) as i32;
        let next = (at + if direction > 0 { 1 } else { -1 }).clamp(0, self.tools.len() as i32 - 1) as usize;
        if self.tools[next] != self.tool {
            self.set_tool(self.tools[next]);
            return Some(self.tool);
        }
        None
    }

    /// FL's Pattern-layout Playlist look: Slip before Slice (FL's order) and the other glyphs. False
    /// when it was already that way. The glyphs are host glue.
    pub fn set_fl_playlist_look(&mut self, on: bool) -> bool {
        if on == self.fl_playlist_look {
            return false;
        }
        self.fl_playlist_look = on;
        let knife = self.tools.iter().position(|t| *t == EditTool::Knife);
        let slip = self.tools.iter().position(|t| *t == EditTool::Slip);
        if let (Some(knife), Some(slip)) = (knife, slip) {
            self.tools.swap(knife, slip);
        }
        true
    }

    pub fn fl_playlist_look(&self) -> bool {
        self.fl_playlist_look
    }

    /// The strip's width with `button_width` for each tool: the wells' gaps included.
    pub fn ideal_width(&self, button_width: i32) -> i32 {
        let mut groups = 0;
        for (i, tool) in self.tools.iter().enumerate() {
            if i == 0 || tool_group(*tool) != tool_group(self.tools[i - 1]) {
                groups += 1;
            }
        }
        self.tools.len() as i32 * button_width + (groups - 1).max(0) * TOOL_GROUP_GAP
    }
}

/// One row of FL's middle + right click "Mode" column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolModeItem {
    pub tool: EditTool,
    pub name: &'static str,
    pub ticked: bool,
}

/// That column: every tool of the strip, the one in use ticked.
pub fn tool_mode_items(strip: &ToolStrip) -> Vec<ToolModeItem> {
    strip
        .tools()
        .iter()
        .map(|t| {
            let info = edit_tool_info(*t);
            ToolModeItem { tool: *t, name: info.name, ticked: *t == strip.tool() }
        })
        .collect()
}

// --- quick zoom menu -------------------------------------------------------------------------

/// An item of the Zoom tool's right-click menu (or a separator).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZoomItem {
    Entry { id: String, text: &'static str, enabled: bool },
    Separator,
}

/// FL's Zoom tool icon right-click menu. `prefix` is `"pianoRoll."` or `"playlist."`; the ids are
/// `prefix + id`. The Piano Roll has FL's step-sequencer zoom greyed out (LYNX has no step sequencer
/// there); the Playlist's performance-clip zoom follows `performance_clips`.
pub fn quick_zoom_menu(prefix: &str, performance_clips: bool) -> Vec<ZoomItem> {
    let entry = |id: &str, text, enabled| ZoomItem::Entry {
        id: format!("{prefix}{id}"),
        text,
        enabled,
    };
    vec![
        entry("zoomIn", "Zoom in", true),
        entry("zoomOut", "Zoom out", true),
        ZoomItem::Separator,
        entry("zoom1", "Quick zoom 1", true),
        entry("zoom2", "Quick zoom 2", true),
        entry("zoom3", "Quick zoom 3", true),
        ZoomItem::Separator,
        entry("zoomAll", "Zoom out far", true),
        entry("zoomSelection", "Zoom on selection", true),
        ZoomItem::Separator,
        if prefix == "playlist." {
            entry("zoomPerformance", "Zoom on performance clips", performance_clips)
        } else {
            entry("zoomStepSequencer", "Step sequencer mode zoom", false)
        },
    ]
}

// --- grid ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    /// free (whole ticks)
    None,
    /// "Line": follows the lines the editor is drawing at its zoom
    Screen,
    /// "Events": the nearest note / clip edge (and ghost notes); otherwise the lines
    Nearest,
    /// a fixed fraction of a step or beat
    Ticks,
    /// whole bars
    Bar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridOption {
    pub kind: GridKind,
    /// For `GridKind::Ticks`.
    pub ticks: i32,
    pub name: &'static str,
}

/// The grid choices, FL's order.
pub fn grid_options() -> &'static [GridOption] {
    &[
        GridOption { kind: GridKind::None, ticks: 1, name: "No snap" },
        GridOption { kind: GridKind::Screen, ticks: 0, name: "Line (follows zoom)" },
        GridOption { kind: GridKind::Nearest, ticks: 0, name: "Events (edges)" },
        GridOption { kind: GridKind::Ticks, ticks: TICKS_PER_STEP / 6, name: "1/6 step" },
        GridOption { kind: GridKind::Ticks, ticks: TICKS_PER_STEP / 4, name: "1/4 step" },
        GridOption { kind: GridKind::Ticks, ticks: TICKS_PER_STEP / 3, name: "1/3 step" },
        GridOption { kind: GridKind::Ticks, ticks: TICKS_PER_STEP / 2, name: "1/2 step" },
        GridOption { kind: GridKind::Ticks, ticks: TICKS_PER_STEP, name: "Step" },
        GridOption { kind: GridKind::Ticks, ticks: PPQ as i32 / 3, name: "1/3 beat" },
        GridOption { kind: GridKind::Ticks, ticks: PPQ as i32 / 2, name: "1/2 beat" },
        GridOption { kind: GridKind::Ticks, ticks: PPQ as i32, name: "Beat" },
        GridOption { kind: GridKind::Bar, ticks: 0, name: "Bar" },
    ]
}

pub const NONE_OPTION: usize = 0;
pub const SCREEN_OPTION: usize = 1;
/// The editors' combo: id 1 = "Follow global", id i + 2 = `grid_options()[i]`.
pub const FOLLOW_ID: i32 = 1;

fn clamp_option(index: usize) -> usize {
    index.min(grid_options().len() - 1)
}

/// "Main: Line": the editors' entry that follows the toolbar snap, by its current name.
pub fn grid_main_text(global_option: usize) -> String {
    let option = &grid_options()[clamp_option(global_option)];
    format!("Main: {}", option.name.split(" (").next().unwrap_or(option.name))
}

/// The option an editor combo stands for (`id` is its selected id, resolving "Follow global").
pub fn grid_resolve(editor_id: i32, global_option: usize) -> usize {
    let index = if editor_id <= FOLLOW_ID { global_option } else { (editor_id - 2) as usize };
    clamp_option(index)
}

/// What an option does, in one sentence.
pub fn grid_describe(option: &GridOption) -> String {
    match option.kind {
        GridKind::None => "free: notes and clips move by single ticks".into(),
        GridKind::Screen => "snaps to the grid lines drawn at this zoom (zoom in for a finer grid)".into(),
        GridKind::Nearest => {
            "snaps to the nearest start or end of another note or clip (ghost notes too); elsewhere to the lines".into()
        }
        GridKind::Bar => "snaps to whole bars".into(),
        GridKind::Ticks => format!("a fixed grid of {}", option.name),
    }
}

/// The grid state the editors share with the toolbar (`EditorGlobals`' grid half).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridState {
    option: usize,
    last: usize,
}

impl Default for GridState {
    fn default() -> Self {
        Self { option: SCREEN_OPTION, last: SCREEN_OPTION }
    }
}

impl GridState {
    pub fn option(&self) -> usize {
        self.option
    }

    /// The last grid that was not "No snap" (Backspace turns snap back on with it).
    pub fn last_option(&self) -> usize {
        self.last
    }

    /// True when it changed. An out-of-range index clamps into the list.
    pub fn set_option(&mut self, option: usize) -> bool {
        let option = clamp_option(option);
        if option == self.option {
            return false;
        }
        if self.option != NONE_OPTION {
            self.last = self.option;
        }
        self.option = option;
        true
    }

    /// Backspace: between the last grid and "No snap".
    pub fn toggle(&mut self) -> bool {
        let next = if self.option == NONE_OPTION { self.last } else { NONE_OPTION };
        self.set_option(next)
    }
}

/// The rest of the shared editor state worth keeping out of the UI: the default note length.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorGlobals {
    pub grid: GridState,
    /// New notes' length in ticks; 0 = the length of the last note clicked or resized.
    default_note_length: i64,
}

impl EditorGlobals {
    pub fn default_note_length(&self) -> i64 {
        self.default_note_length
    }

    /// True when it changed; a negative length is 0.
    pub fn set_default_note_length(&mut self, ticks: i64) -> bool {
        let ticks = ticks.max(0);
        if ticks == self.default_note_length {
            return false;
        }
        self.default_note_length = ticks;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_its_name_key_and_id() {
        let tools = edit_tools();
        assert_eq!(tools.len(), 10);
        let ids: Vec<_> = tools.iter().map(|t| edit_tool_id(t.tool)).collect();
        assert_eq!(ids, ["pencil", "brush", "drumPaint", "eraser", "mute", "knife", "lasso", "zoom", "listen", "slip"]);
        assert_eq!(edit_tool_info(EditTool::Knife).key, 'C');
        // every tool once, every key once
        let mut keys: Vec<_> = tools.iter().map(|t| t.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), tools.len());
        // an unknown tool falls back to the first entry
        assert_eq!(edit_tool_info(EditTool::Pencil).tool, EditTool::Pencil);
    }

    #[test]
    fn the_tools_sit_in_three_wells() {
        assert_eq!(tool_group(EditTool::Pencil), 0);
        assert_eq!(tool_group(EditTool::DrumPaint), 0);
        assert_eq!(tool_group(EditTool::Slip), 1);
        assert_eq!(tool_group(EditTool::Knife), 1);
        assert_eq!(tool_group(EditTool::Lasso), 2);
        assert_eq!(tool_group(EditTool::Listen), 2);
    }

    #[test]
    fn the_strips_have_the_editors_tools_in_order() {
        // the Playlist: Slip, no drum brush
        let playlist = ToolStrip::new(true);
        assert_eq!(
            playlist.tools(),
            [
                EditTool::Pencil,
                EditTool::Brush,
                EditTool::Eraser,
                EditTool::Mute,
                EditTool::Knife,
                EditTool::Slip,
                EditTool::Lasso,
                EditTool::Zoom,
                EditTool::Listen
            ]
            .as_slice()
        );
        // the Piano Roll: the drum brush, no Slip
        let piano = ToolStrip::new(false);
        assert_eq!(
            piano.tools(),
            [
                EditTool::Pencil,
                EditTool::Brush,
                EditTool::DrumPaint,
                EditTool::Eraser,
                EditTool::Mute,
                EditTool::Knife,
                EditTool::Lasso,
                EditTool::Zoom,
                EditTool::Listen
            ]
            .as_slice()
        );
        assert_eq!(piano.tool(), EditTool::Pencil);
    }

    #[test]
    fn picking_and_stepping_a_tool() {
        let mut strip = ToolStrip::new(true);
        assert!(strip.set_tool(EditTool::Zoom));
        assert_eq!(strip.tool(), EditTool::Zoom);
        // one right: Listen, the last one; further steps stop there
        assert_eq!(strip.step(1), Some(EditTool::Listen));
        assert_eq!(strip.step(1), None);
        assert_eq!(strip.step(-1), Some(EditTool::Zoom));
        assert_eq!(strip.step(0), None);
        // a tool not in this strip is refused
        assert!(!strip.set_tool(EditTool::DrumPaint));
        assert_eq!(strip.tool(), EditTool::Zoom);
    }

    #[test]
    fn fl_playlist_look_puts_slip_before_slice_once() {
        let mut strip = ToolStrip::new(true);
        assert!(strip.set_fl_playlist_look(true));
        assert_eq!(strip.tools()[4], EditTool::Slip);
        assert_eq!(strip.tools()[5], EditTool::Knife);
        // already there: no second swap
        assert!(!strip.set_fl_playlist_look(true));
        assert_eq!(strip.tools()[4], EditTool::Slip);
        assert!(strip.set_fl_playlist_look(false));
        assert_eq!(strip.tools()[4], EditTool::Knife);
        // the Piano Roll has no Slip: the flag changes, the order does not
        let mut piano = ToolStrip::new(false);
        let before = piano.tools().to_vec();
        assert!(piano.set_fl_playlist_look(true));
        assert_eq!(piano.tools(), before.as_slice());
    }

    #[test]
    fn the_ideal_width_counts_each_well_gap() {
        let strip = ToolStrip::new(true); // 9 tools, 3 wells
        assert_eq!(strip.ideal_width(24), 9 * 24 + 2 * TOOL_GROUP_GAP);
        // no buttons: no negative gap
        let empty = ToolStrip { tool: EditTool::Pencil, tools: vec![], fl_playlist_look: false };
        assert_eq!(empty.ideal_width(24), 0);
    }

    #[test]
    fn the_mode_column_ticks_the_tool_in_use() {
        let mut strip = ToolStrip::new(true);
        strip.set_tool(EditTool::Mute);
        let items = tool_mode_items(&strip);
        assert_eq!(items.len(), strip.tools().len());
        assert_eq!(items.iter().filter(|i| i.ticked).count(), 1);
        assert_eq!(items.iter().find(|i| i.ticked).unwrap().tool, EditTool::Mute);
        assert_eq!(items[0].name, "Draw");
    }

    #[test]
    fn the_quick_zoom_menu_per_editor() {
        let piano = quick_zoom_menu("pianoRoll.", false);
        assert_eq!(piano.iter().filter(|i| matches!(i, ZoomItem::Separator)).count(), 3);
        assert_eq!(
            piano.iter().filter_map(|i| match i { ZoomItem::Entry { id, .. } => Some(id.as_str()), _ => None }).collect::<Vec<_>>(),
            [
                "pianoRoll.zoomIn",
                "pianoRoll.zoomOut",
                "pianoRoll.zoom1",
                "pianoRoll.zoom2",
                "pianoRoll.zoom3",
                "pianoRoll.zoomAll",
                "pianoRoll.zoomSelection",
                "pianoRoll.zoomStepSequencer"
            ]
        );
        // the step-sequencer zoom is FL's greyed item: LYNX has no step sequencer in the Piano Roll
        assert!(matches!(piano.last(), Some(ZoomItem::Entry { enabled: false, .. })));
        // the Playlist's performance zoom is enabled only with performance clips
        let playlist = quick_zoom_menu("playlist.", false);
        assert!(matches!(playlist.last(), Some(ZoomItem::Entry { id, enabled: false, .. }) if id == "playlist.zoomPerformance"));
        let playlist = quick_zoom_menu("playlist.", true);
        assert!(matches!(playlist.last(), Some(ZoomItem::Entry { enabled: true, .. })));
    }

    #[test]
    fn the_grid_options_are_fls() {
        let options = grid_options();
        assert_eq!(options.len(), 12);
        assert_eq!(options[NONE_OPTION].kind, GridKind::None);
        assert_eq!(options[SCREEN_OPTION].kind, GridKind::Screen);
        assert_eq!(options.iter().filter(|o| o.kind == GridKind::Ticks).count(), 8);
        // a sixth of a step is FL's shortest note; the beat is the PPQ
        assert_eq!(options[3].ticks, 40);
        assert_eq!(options[7].ticks, TICKS_PER_STEP);
        assert_eq!(options[10].ticks, PPQ as i32);
        // every fixed grid has a positive step
        assert!(options.iter().filter(|o| o.kind == GridKind::Ticks).all(|o| o.ticks > 0));
    }

    #[test]
    fn resolving_follow_global_and_describing() {
        assert_eq!(grid_main_text(SCREEN_OPTION), "Main: Line");
        assert_eq!(grid_main_text(999), "Main: Bar"); // clamped
        // the editor's "Follow global" entry and anything below it follow the toolbar
        assert_eq!(grid_resolve(FOLLOW_ID, 7), 7);
        assert_eq!(grid_resolve(0, 5), 5);
        // id i + 2 = option i
        assert_eq!(grid_resolve(9, 0), 7);
        assert_eq!(grid_resolve(999, 0), 11); // clamped
        assert_eq!(grid_describe(&grid_options()[NONE_OPTION]), "free: notes and clips move by single ticks");
        assert_eq!(grid_describe(&grid_options()[11]), "snaps to whole bars");
        assert_eq!(grid_describe(&grid_options()[7]), "a fixed grid of Step");
    }

    #[test]
    fn backspace_goes_between_no_snap_and_the_last_grid() {
        let mut grid = GridState::default();
        assert_eq!(grid.option(), SCREEN_OPTION);
        assert!(grid.set_option(5));
        assert_eq!(grid.last_option(), SCREEN_OPTION);
        assert!(grid.toggle());
        assert_eq!(grid.option(), NONE_OPTION);
        // turning "No snap" on again does not move the remembered grid
        assert_eq!(grid.last_option(), 5);
        assert!(grid.toggle());
        assert_eq!(grid.option(), 5);
        // the same option again changes nothing
        assert!(!grid.set_option(5));
        // moving to "No snap" does change, once
        assert!(grid.set_option(NONE_OPTION));
        assert!(!grid.set_option(NONE_OPTION));
        // out of range clamps
        assert!(grid.set_option(999));
        assert_eq!(grid.option(), 11);
    }

    #[test]
    fn the_default_note_length_never_goes_negative() {
        let mut globals = EditorGlobals::default();
        assert_eq!(globals.default_note_length(), 0);
        assert!(globals.set_default_note_length(240));
        assert!(!globals.set_default_note_length(240));
        assert!(globals.set_default_note_length(-10));
        assert_eq!(globals.default_note_length(), 0);
    }
}

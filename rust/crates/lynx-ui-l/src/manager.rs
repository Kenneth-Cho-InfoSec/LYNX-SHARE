//! Port of the JUCE-free logic of `src/ui/PluginManager.cpp`: the status column's text, the
//! header column → sort order mapping and the row counts. The table, the menus, the scan
//! controls and the sample rows of --snapshot are host glue.

use lynx_core::preferences::{PluginRow, PluginSort, PluginStatus};

/// The table's columns (ids as in the C++ header).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    Favourite,
    #[default]
    Name,
    Vendor,
    Type,
    Format,
    Status,
    File,
    Bits,
    Separate,
    Hidden,
}

/// The sort the table's header asks for; every other column sorts by name.
pub fn sort_for_column(column: Column) -> PluginSort {
    match column {
        Column::Vendor => PluginSort::Vendor,
        Column::Type => PluginSort::Type,
        Column::Format => PluginSort::Format,
        Column::Status => PluginSort::Status,
        _ => PluginSort::Name,
    }
}

pub fn status_text(status: PluginStatus) -> &'static str {
    match status {
        PluginStatus::Failed => "Failed to load",
        PluginStatus::MissingFile => "File not found",
        PluginStatus::Ok => "OK",
    }
}

/// (instruments, effects, with problems): a failed or missing plugin counts as a problem.
pub fn plugin_counts(rows: &[PluginRow]) -> (i32, i32, i32) {
    let (mut instruments, mut effects, mut failed) = (0, 0, 0);
    for r in rows {
        if r.status != PluginStatus::Ok {
            failed += 1;
        } else if r.instrument {
            instruments += 1;
        } else {
            effects += 1;
        }
    }
    (instruments, effects, failed)
}

/// What a click on a cell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    None,
    /// right-click: choose the row, then show its menu
    SelectAndMenu,
    ToggleFavourite,
    ToggleSeparate,
    ToggleHidden,
}

/// A click on a cell (the popup button opens the row menu instead).
pub fn click_action(column: Column, popup: bool) -> RowAction {
    if popup {
        return RowAction::SelectAndMenu;
    }
    match column {
        Column::Favourite => RowAction::ToggleFavourite,
        Column::Separate => RowAction::ToggleSeparate,
        Column::Hidden => RowAction::ToggleHidden,
        _ => RowAction::None,
    }
}

/// A double click: on any other column it is a favourite toggle (FL's shortcut).
pub fn double_click_action(column: Column) -> RowAction {
    match column {
        Column::Favourite | Column::Separate | Column::Hidden => RowAction::None,
        _ => RowAction::ToggleFavourite,
    }
}

/// The row menu's items, each present or not (a present one can still be disabled).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowMenu {
    pub favourite: bool,
    pub hide: bool,
    pub try_again: bool,
    pub remove: bool,
    pub show_in_folder: bool,
    pub copy_path: bool,
}

/// What the row offers: the favourite / hide items for a known plugin, "try again" for a
/// failed scan, remove always (enabled when the manager is persistent), show-in-folder only for
/// an absolute path that exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowMenuState {
    pub has_id: bool,
    pub failed: bool,
    pub persistent: bool,
    pub scan_running: bool,
    pub file_is_absolute_and_exists: bool,
}

pub fn row_menu(s: RowMenuState) -> RowMenu {
    RowMenu {
        favourite: s.has_id,
        hide: s.has_id,
        try_again: s.failed,
        remove: true,
        show_in_folder: s.file_is_absolute_and_exists,
        copy_path: true,
    }
}

/// "Try again" and "Remove" are enabled only while nothing is scanning / when the manager is persistent.
pub fn try_again_enabled(s: RowMenuState) -> bool {
    s.failed && s.persistent && !s.scan_running
}

/// The tooltip of a cell, before the plugin's file path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooltipKind {
    Favourite,
    Separate,
    Hidden,
    FailedScan,
    File,
}

pub fn tooltip_kind(column: Column, status: PluginStatus) -> TooltipKind {
    match column {
        Column::Favourite => TooltipKind::Favourite,
        Column::Separate => TooltipKind::Separate,
        Column::Hidden => TooltipKind::Hidden,
        Column::Status if status == PluginStatus::Failed => TooltipKind::FailedScan,
        _ => TooltipKind::File,
    }
}

/// The filter buttons, in the picker's order.
pub const FILTER_NAMES: [&str; 6] = ["All", "Instruments", "Effects", "Favourites", "Failed", "Hidden"];

/// A table column's fixed layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSpec {
    pub column: Column,
    pub title: &'static str,
    pub width: i32,
    pub min: i32,
    pub max: i32,
    pub resizable: bool,
    pub sortable: bool,
}

/// The header's columns; the Bits column only where the 32-bit bridge exists.
pub fn columns(bridge32: bool) -> Vec<ColumnSpec> {
    let mut out = vec![
        ColumnSpec { column: Column::Favourite, title: "\u{2605}", width: 30, min: 30, max: 30, resizable: false, sortable: false },
        ColumnSpec { column: Column::Name, title: "Name", width: 190, min: 80, max: 400, resizable: true, sortable: true },
        ColumnSpec { column: Column::Vendor, title: "Vendor", width: 140, min: 60, max: 300, resizable: true, sortable: true },
        ColumnSpec { column: Column::Type, title: "Type", width: 90, min: 60, max: 160, resizable: true, sortable: true },
        ColumnSpec { column: Column::Format, title: "Format", width: 64, min: 50, max: 100, resizable: true, sortable: true },
    ];
    if bridge32 {
        out.push(ColumnSpec { column: Column::Bits, title: "Bits", width: 52, min: 40, max: 80, resizable: true, sortable: false });
    }
    out.push(ColumnSpec { column: Column::Status, title: "Status", width: 110, min: 70, max: 200, resizable: true, sortable: true });
    out.push(ColumnSpec { column: Column::Separate, title: "Separate process", width: 116, min: 60, max: 180, resizable: true, sortable: false });
    out.push(ColumnSpec { column: Column::Hidden, title: "Hidden", width: 64, min: 50, max: 120, resizable: true, sortable: false });
    out.push(ColumnSpec { column: Column::File, title: "File", width: 300, min: 80, max: 2000, resizable: true, sortable: true });
    out
}

/// The rows --snapshot shows (free plugins; one failed, one moved away).
pub fn sample_rows() -> Vec<PluginRow> {
    let row = |name: &str, vendor: &str, format: &str, category: &str, file: &str, id: &str, instrument: bool, status: PluginStatus, favourite: bool| PluginRow {
        name: name.to_owned(),
        vendor: vendor.to_owned(),
        format: format.to_owned(),
        category: category.to_owned(),
        file: file.to_owned(),
        id: id.to_owned(),
        instrument,
        status,
        favourite,
        ..Default::default()
    };
    vec![
        row("Vital", "Vital Audio", "VST3", "Synth", "C:\\Program Files\\Common Files\\VST3\\Vital.vst3", "VST3-Vital", true, PluginStatus::Ok, true),
        row("Surge XT", "Surge Synth Team", "CLAP", "Synth", "C:\\Program Files\\Common Files\\CLAP\\Surge XT.clap", "CLAP-Surge", true, PluginStatus::Ok, true),
        row("Dexed", "Digital Suburban", "VST3", "Synth", "C:\\Program Files\\Common Files\\VST3\\Dexed.vst3", "VST3-Dexed", true, PluginStatus::Ok, false),
        row("TDR Nova", "Tokyo Dawn Labs", "VST3", "EQ", "C:\\Program Files\\Common Files\\VST3\\TDR Nova.vst3", "VST3-Nova", false, PluginStatus::Ok, false),
        PluginRow { separate: true, ..row("Valhalla Supermassive", "Valhalla DSP", "VST3", "Reverb", "C:\\Program Files\\Common Files\\VST3\\ValhallaSupermassive.vst3", "VST3-VS", false, PluginStatus::Ok, false) },
        row("OTT", "Xfer Records", "VST3", "Dynamics", "C:\\Program Files\\Common Files\\VST3\\OTT.vst3", "VST3-OTT", false, PluginStatus::Ok, false),
        PluginRow { hidden: true, ..row("Surge XT Effects", "Surge Synth Team", "CLAP", "Fx", "C:\\Program Files\\Common Files\\CLAP\\Surge XT Effects.clap", "CLAP-SurgeFx", false, PluginStatus::Ok, false) },
        row("Spectral Gate", "", "VST3", "", "D:\\Old plugins\\SpectralGate.vst3", "", false, PluginStatus::Failed, false),
        row("Analog Strings", "Free Instruments", "VST3", "Synth", "E:\\VST3\\Analog Strings.vst3", "VST3-AS", true, PluginStatus::MissingFile, false),
    ]
}

// --- the panel's widget state (PluginManagerPanel) ---------------------------------------------------

use lynx_core::preferences::{visible_plugins, PluginFilter};

pub const FILTERS: [PluginFilter; 6] = [
    PluginFilter::All,
    PluginFilter::Instruments,
    PluginFilter::Effects,
    PluginFilter::Favourites,
    PluginFilter::Failed,
    PluginFilter::Hidden,
];

pub fn filter_for_index(i: usize) -> Option<PluginFilter> {
    FILTERS.get(i).copied()
}
pub fn filter_index(filter: PluginFilter) -> usize {
    FILTERS.iter().position(|f| *f == filter).unwrap_or(0)
}

/// The panel state behind the table widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct ManagerState {
    pub rows: Vec<PluginRow>,
    pub visible: Vec<i32>,
    pub search: String,
    pub filter: PluginFilter,
    pub sort_column: Column,
    pub descending: bool,
    /// the selected visible row, -1 none
    pub selected: i32,
    pub persistent: bool,
    /// every plugin runs separate (the column then only draws dim ticks)
    pub all_separate: bool,
}

impl Default for ManagerState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            visible: Vec::new(),
            search: String::new(),
            filter: PluginFilter::All,
            sort_column: Column::Name,
            descending: false,
            selected: 0,
            persistent: false,
            all_separate: false,
        }
    }
}

impl ManagerState {
    pub fn new(rows: Vec<PluginRow>, persistent: bool) -> Self {
        let mut s = Self { rows, persistent, sort_column: Column::Name, ..Default::default() };
        s.refilter();
        s
    }

    pub fn refilter(&mut self) {
        self.visible = visible_plugins(
            &self.rows,
            &self.search,
            self.filter,
            sort_for_column(self.sort_column),
            self.descending,
        );
        if self.selected >= self.visible.len() as i32 {
            self.selected = -1;
        }
    }

    pub fn set_search(&mut self, text: &str) {
        self.search = text.to_owned();
        self.refilter();
    }

    /// A filter button click: only the button that turns on changes the filter (radio group).
    pub fn click_filter(&mut self, index: usize, toggled_on: bool) {
        if toggled_on {
            if let Some(f) = filter_for_index(index) {
                self.filter = f;
                self.refilter();
            }
        }
    }

    pub fn count_text(&self) -> String {
        let (i, e, f) = plugin_counts(&self.rows);
        format!("{i} instruments, {e} effects, {f} with problems")
    }

    /// The empty hint shows only for the real (persistent) empty list.
    pub fn empty_hint_visible(&self) -> bool {
        self.persistent && self.rows.is_empty()
    }

    pub fn row_at(&self, visible_row: i32) -> Option<&PluginRow> {
        let idx = *self.visible.get(visible_row.max(0) as usize)?;
        if visible_row < 0 {
            return None;
        }
        self.rows.get(idx as usize)
    }

    pub fn select(&mut self, visible_row: i32) {
        self.selected = if visible_row >= 0 && (visible_row as usize) < self.visible.len() { visible_row } else { -1 };
    }

    pub fn background_click(&mut self) {
        self.selected = -1;
    }

    fn underlying(&self, visible_row: i32) -> Option<usize> {
        if visible_row < 0 {
            return None;
        }
        self.visible.get(visible_row as usize).map(|i| *i as usize)
    }

    /// Toggle a favourite; returns `(id, now_favourite)` for the host to persist.
    pub fn toggle_favourite(&mut self, visible_row: i32) -> Option<(String, bool)> {
        let idx = self.underlying(visible_row)?;
        if self.rows[idx].id.is_empty() {
            return None;
        }
        self.rows[idx].favourite = !self.rows[idx].favourite;
        let out = (self.rows[idx].id.clone(), self.rows[idx].favourite);
        if self.filter == PluginFilter::Favourites {
            self.refilter();
        }
        Some(out)
    }

    pub fn toggle_hidden(&mut self, visible_row: i32) -> Option<(String, bool)> {
        let idx = self.underlying(visible_row)?;
        if self.rows[idx].id.is_empty() {
            return None;
        }
        self.rows[idx].hidden = !self.rows[idx].hidden;
        let out = (self.rows[idx].id.clone(), self.rows[idx].hidden);
        if self.filter == PluginFilter::Hidden {
            self.refilter();
        }
        Some(out)
    }

    /// The C++ guards on the Separate column/row action.
    pub fn can_toggle_separate(&self, row: &PluginRow) -> bool {
        !row.id.is_empty() && row.status != PluginStatus::Failed && row.bits != "32" && !self.all_separate
    }

    pub fn toggle_separate(&mut self, visible_row: i32) -> Option<(String, bool)> {
        let idx = self.underlying(visible_row)?;
        if !self.can_toggle_separate(&self.rows[idx]) {
            return None;
        }
        self.rows[idx].separate = !self.rows[idx].separate;
        Some((self.rows[idx].name.clone(), self.rows[idx].separate))
    }
}

/// Type-to-jump (core/TypeAhead.h): quick typing narrows a prefix, the same letter again
/// cycles to the next row starting with it. One state per list owner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeAhead {
    pub owner: String,
    pub typed: String,
    pub last_ms: u32,
}

pub const TYPEAHEAD_TIMEOUT_MS: u32 = 1000;

fn typeahead_key(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c == '\t' {
            break;
        }
        if c == '\u{1}' || (out.is_empty() && (c == ' ' || c == '\u{a0}')) {
            continue;
        }
        out.push(lower_char(c));
    }
    out
}

fn lower_char(c: char) -> char {
    match c {
        'A'..='Z' => ((c as u32) + 32) as u8 as char,
        '\u{c0}'..='\u{de}' if c != '\u{d7}' => char::from_u32(c as u32 + 32).unwrap_or(c),
        _ => c,
    }
}

impl TypeAhead {
    pub fn typed_char(&mut self, owner: &str, typed: char, now_ms: u32, current: i32, texts: &[String]) -> i32 {
        let count = texts.len() as i32;
        if count <= 0 || (typed as u32) < 32 || typed as u32 == 0x7f {
            return -1;
        }
        if owner != self.owner || now_ms.wrapping_sub(self.last_ms) > TYPEAHEAD_TIMEOUT_MS {
            self.typed.clear();
        }
        self.owner = owner.to_owned();
        self.last_ms = now_ms;
        if self.typed.is_empty() && typed == ' ' {
            return -1;
        }
        self.typed.push(lower_char(typed));
        let one_letter = self.typed.chars().all(|c| c == self.typed.chars().next().unwrap());
        let prefix: String = if one_letter {
            self.typed.chars().next().unwrap().to_string()
        } else {
            self.typed.clone()
        };
        let start = if one_letter { current + 1 } else if current < 0 { 0 } else { current };
        for i in 0..count {
            let row = ((start % count + count) + i) % count;
            if typeahead_key(&texts[row as usize]).starts_with(&prefix) {
                return row;
            }
        }
        -1
    }
}

// --- cell drawing -------------------------------------------------------------------------------------

/// A theme colour role a cell paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellColour {
    TextPrimary,
    TextSecondary,
    TextDisabled,
    Warning,
    LedOn,
    Accent,
}

/// The checkbox a Separate/Hidden cell stamps (10, h/2−7, 14, 14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxDraw {
    pub ticked: bool,
    pub dim: bool,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

/// What one cell paints: text (often empty), its colour, a checkbox, and the status dot colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellDraw {
    pub text: String,
    pub colour: CellColour,
    pub checkbox: Option<CheckboxDraw>,
    /// the status column's dot
    pub dot: Option<CellColour>,
}

impl Default for CellColour {
    fn default() -> Self {
        CellColour::TextPrimary
    }
}

pub fn cell_draw(row: &PluginRow, column: Column, height: i32, all_separate: bool) -> CellDraw {
    let ok = row.status == PluginStatus::Ok;
    let checkbox = |ticked: bool, dim: bool| CheckboxDraw {
        ticked,
        dim,
        x: 10.0,
        y: height as f32 / 2.0 - 7.0,
        size: 14.0,
    };
    match column {
        Column::Favourite => {
            if row.id.is_empty() {
                CellDraw::default()
            } else {
                CellDraw {
                    text: if row.favourite { "★" } else { "☆" }.into(),
                    colour: if row.favourite { CellColour::Warning } else { CellColour::TextDisabled },
                    ..Default::default()
                }
            }
        }
        Column::Name => CellDraw {
            text: row.name.clone(),
            colour: if ok && !row.hidden { CellColour::TextPrimary } else { CellColour::TextSecondary },
            ..Default::default()
        },
        Column::Vendor => CellDraw { text: row.vendor.clone(), colour: CellColour::TextSecondary, ..Default::default() },
        Column::Type => CellDraw {
            text: if row.status == PluginStatus::Failed {
                "-".into()
            } else if row.instrument {
                "Instrument".into()
            } else {
                "Effect".into()
            },
            colour: CellColour::TextSecondary,
            ..Default::default()
        },
        Column::Format => CellDraw { text: row.format.clone(), colour: CellColour::TextSecondary, ..Default::default() },
        Column::Bits => CellDraw { text: row.bits.clone(), colour: CellColour::TextSecondary, ..Default::default() },
        Column::Separate => {
            if row.id.is_empty() || row.status == PluginStatus::Failed {
                CellDraw::default()
            } else if row.bits == "32" {
                CellDraw { text: "-".into(), colour: CellColour::TextDisabled, ..Default::default() }
            } else {
                CellDraw {
                    checkbox: Some(checkbox(row.separate || all_separate, all_separate)),
                    colour: CellColour::TextPrimary,
                    ..Default::default()
                }
            }
        }
        Column::Hidden => {
            if row.id.is_empty() {
                CellDraw::default()
            } else {
                CellDraw {
                    checkbox: Some(checkbox(row.hidden, false)),
                    colour: CellColour::TextPrimary,
                    ..Default::default()
                }
            }
        }
        Column::Status => {
            let dot = if ok {
                CellColour::LedOn
            } else if row.status == PluginStatus::Failed {
                CellColour::Accent
            } else {
                CellColour::Warning
            };
            CellDraw {
                text: status_text(row.status).into(),
                colour: if ok { CellColour::TextSecondary } else { dot },
                dot: Some(dot),
                ..Default::default()
            }
        }
        Column::File => CellDraw { text: row.file.clone(), colour: CellColour::TextDisabled, ..Default::default() },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowBackground {
    Selected,
    Alternate,
    None,
}

pub fn row_background(visible_row: i32, selected: bool) -> RowBackground {
    if selected {
        RowBackground::Selected
    } else if visible_row % 2 == 1 {
        RowBackground::Alternate
    } else {
        RowBackground::None
    }
}

/// One row-menu item as drawn: label, tick, enabled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItemDraw {
    pub label: String,
    pub ticked: bool,
    pub enabled: bool,
}

/// The row menu's items in order (separators have an empty label).
pub fn row_menu_items(row: &PluginRow, s: RowMenuState) -> Vec<MenuItemDraw> {
    let mut out = Vec::new();
    if !row.id.is_empty() {
        out.push(MenuItemDraw {
            label: if row.favourite { "Remove from favourites" } else { "Add to favourites" }.into(),
            ticked: false,
            enabled: true,
        });
        out.push(MenuItemDraw { label: "Hide from the plugin lists".into(), ticked: row.hidden, enabled: true });
    }
    if row.status == PluginStatus::Failed {
        out.push(MenuItemDraw {
            label: "Try again (scan this file now)".into(),
            ticked: false,
            enabled: try_again_enabled(s),
        });
    }
    out.push(MenuItemDraw {
        label: "Remove from the list".into(),
        ticked: false,
        enabled: s.persistent,
    });
    out.push(MenuItemDraw { label: String::new(), ticked: false, enabled: false });
    out.push(MenuItemDraw {
        label: "Show in folder".into(),
        ticked: false,
        enabled: s.file_is_absolute_and_exists,
    });
    out.push(MenuItemDraw { label: "Copy path".into(), ticked: false, enabled: true });
    out
}

// --- scan controls + panel layout ---------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanStateInfo {
    pub running: bool,
    pub progress: f64,
    pub file: String,
    pub finished: i32,
    pub found: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScanWidgets {
    pub progress_visible: bool,
    pub stop_enabled: bool,
    pub scan_new_enabled: bool,
    pub rescan_enabled: bool,
    pub add_file_enabled: bool,
    pub status_text: String,
}

pub fn scan_widgets(state: &ScanStateInfo, persistent: bool) -> ScanWidgets {
    let enabled = persistent && !state.running;
    ScanWidgets {
        progress_visible: state.running,
        stop_enabled: state.running,
        scan_new_enabled: enabled,
        rescan_enabled: enabled,
        add_file_enabled: enabled,
        status_text: if state.running {
            format!("Scanning: {}", state.file)
        } else if state.finished > 0 {
            if state.found == 1 {
                "Last scan: 1 new plugin.".into()
            } else {
                format!("Last scan: {} new plugins.", state.found)
            }
        } else {
            "Each plugin file is examined in a separate process: one that crashes is marked as failed and skipped later."
                .into()
        },
    }
}

pub fn can_start_scan(persistent: bool, running: bool) -> bool {
    persistent && !running
}

/// The 4 Hz timer's reload rule: on finish, or every 8th tick while scanning.
#[derive(Clone, Debug, Default)]
pub struct ScanPoll {
    pub last_finished: i32,
    pub ticks: i32,
}
impl ScanPoll {
    pub fn poll(&mut self, state: &ScanStateInfo) -> bool {
        if state.finished != self.last_finished {
            self.last_finished = state.finished;
            true
        } else if state.running {
            self.ticks += 1;
            self.ticks % 8 == 0
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    fn take_left(&mut self, w: i32) -> Rect {
        let r = Rect::new(self.x, self.y, w.min(self.w.max(0)), self.h);
        self.x += r.w;
        self.w -= r.w;
        r
    }
    fn take_right(&mut self, w: i32) -> Rect {
        let ww = w.min(self.w.max(0));
        let r = Rect::new(self.x + self.w - ww, self.y, ww, self.h);
        self.w -= ww;
        r
    }
    fn drop_left(&mut self, n: i32) {
        let t = self.take_left(n);
        let _ = t;
    }
    fn drop_right(&mut self, n: i32) {
        let _ = self.take_right(n);
    }
    fn take_top(&mut self, h: i32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h.min(self.h.max(0)));
        self.y += r.h;
        self.h -= r.h;
        r
    }
    fn take_bottom(&mut self, h: i32) -> Rect {
        let hh = h.min(self.h.max(0));
        let r = Rect::new(self.x, self.y + self.h - hh, self.w, hh);
        self.h -= hh;
        r
    }
    fn drop_top(&mut self, n: i32) {
        let _ = self.take_top(n);
    }
    fn drop_bottom(&mut self, n: i32) {
        let _ = self.take_bottom(n);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ManagerLayout {
    pub search: Rect,
    pub filters: [Rect; 6],
    pub count: Rect,
    pub table: Rect,
    pub scan_new: Rect,
    pub rescan_all: Rect,
    pub stop: Rect,
    pub folders: Rect,
    pub add_file: Rect,
    pub progress: Option<Rect>,
    pub scan_status: Rect,
}

/// `PluginManagerPanel::resized` for a panel of `w`×`h` (14,12 insets).
pub fn manager_layout(w: i32, h: i32, progress_visible: bool) -> ManagerLayout {
    let mut area = Rect::new(14, 12, w - 28, h - 24);
    let mut top = area.take_top(30);
    let search = top.take_left(300.min(top.w / 3));
    top.drop_left(12);
    let filters = std::array::from_fn(|_| top.take_left(90));
    let count = top;
    area.drop_top(10);

    let mut bottom = area.take_bottom(30);
    let add_file = bottom.take_right(150);
    bottom.drop_right(8);
    let folders = bottom.take_right(140);
    bottom.drop_right(16);
    let scan_new = bottom.take_left(170);
    bottom.drop_left(8);
    let rescan_all = bottom.take_left(120);
    bottom.drop_left(8);
    let stop = bottom.take_left(80);
    area.drop_bottom(8);
    let mut status = area.take_bottom(22);
    let progress = progress_visible.then(|| {
        let p = status.take_left(200);
        status.drop_left(10);
        Rect::new(p.x, p.y + 5, p.w, (p.h - 10).max(0))
    });
    let scan_status = status;
    area.drop_bottom(6);
    let table = area;
    ManagerLayout { search, filters, count, table, scan_new, rescan_all, stop, folders, add_file, progress, scan_status }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_texts() {
        assert_eq!(status_text(PluginStatus::Failed), "Failed to load");
        assert_eq!(status_text(PluginStatus::MissingFile), "File not found");
        assert_eq!(status_text(PluginStatus::Ok), "OK");
    }

    #[test]
    fn header_sorting() {
        assert_eq!(sort_for_column(Column::Vendor), PluginSort::Vendor);
        assert_eq!(sort_for_column(Column::Status), PluginSort::Status);
        assert_eq!(sort_for_column(Column::Name), PluginSort::Name);
        assert_eq!(sort_for_column(Column::Favourite), PluginSort::Name);
        assert_eq!(sort_for_column(Column::File), PluginSort::Name);
    }

    #[test]
    fn counts_split_instruments_effects_and_problems() {
        let rows = vec![
            PluginRow { instrument: true, ..Default::default() },
            PluginRow { instrument: false, ..Default::default() },
            PluginRow { instrument: true, status: PluginStatus::Failed, ..Default::default() },
            PluginRow { instrument: false, status: PluginStatus::MissingFile, ..Default::default() },
        ];
        assert_eq!(plugin_counts(&rows), (1, 1, 2));
        assert_eq!(plugin_counts(&[]), (0, 0, 0));
    }

    #[test]
    fn snapshot_rows_and_columns() {
        let rows = sample_rows();
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[4].separate, true);
        assert_eq!(rows[6].hidden, true);
        assert_eq!(plugin_counts(&rows), (3, 4, 2));
        assert_eq!(FILTER_NAMES.len(), 6);

        let cols = columns(true);
        assert_eq!(cols.len(), 10);
        assert_eq!(cols[5].column, Column::Bits);
        assert!(!cols[5].sortable);
        assert_eq!(columns(false).len(), 9);
        assert_eq!(cols[0].title, "\u{2605}");
        assert!(cols.iter().all(|c| c.min <= c.width && c.width <= c.max));
    }

    #[test]
    fn widgets_state_toggles_and_guards() {
        let mut rows = sample_rows();
        rows[0].separate = true;
        let mut state = ManagerState::new(rows, true);
        state.set_search("vital");
        assert_eq!(state.visible.len(), 1);
        assert_eq!(state.count_text(), "3 instruments, 4 effects, 2 with problems");
        state.set_search("");
        state.click_filter(3, true); // Favourites
        assert_eq!(state.filter, PluginFilter::Favourites);
        assert!(state.visible.iter().all(|&i| state.rows[i as usize].favourite));
        state.click_filter(0, false); // a button turning off does nothing
        assert_eq!(state.filter, PluginFilter::Favourites);
        state.click_filter(0, true);
        // toggle favourite on a known row; the failed row (no id) refuses
        let vis = state.visible.iter().position(|&i| state.rows[i as usize].name == "Dexed").unwrap() as i32;
        assert_eq!(state.toggle_favourite(vis), Some(("VST3-Dexed".into(), true)));
        let failed = state.visible.iter().position(|&i| state.rows[i as usize].status == PluginStatus::Failed).unwrap() as i32;
        assert_eq!(state.toggle_favourite(failed), None);
        assert_eq!(state.toggle_hidden(failed), None);
        // separate guards: failed, 32-bit, and all-separate refuse
        assert_eq!(state.toggle_separate(failed), None);
        state.all_separate = true;
        let vital = state.visible.iter().position(|&i| state.rows[i as usize].name == "Vital").unwrap() as i32;
        assert_eq!(state.toggle_separate(vital), None);
        state.all_separate = false;
        assert_eq!(state.toggle_separate(vital), Some(("Vital".into(), false)));
        state.select(999);
        assert_eq!(state.selected, -1);
        state.select(0);
        state.background_click();
        assert_eq!(state.selected, -1);
        assert!(!ManagerState::new(Vec::new(), false).empty_hint_visible());
        assert!(ManagerState::new(Vec::new(), true).empty_hint_visible());
        assert_eq!(filter_index(PluginFilter::Hidden), 5);
        assert_eq!(filter_for_index(9), None);
    }

    #[test]
    fn cell_draws_match_painting() {
        let rows = sample_rows();
        let vital = &rows[0];
        let d = cell_draw(vital, Column::Favourite, 26, false);
        assert_eq!((d.text.as_str(), d.colour), ("★", CellColour::Warning));
        assert_eq!(cell_draw(&rows[2], Column::Favourite, 26, false).text, "☆");
        let failed = rows.iter().find(|r| r.status == PluginStatus::Failed).unwrap();
        assert_eq!(cell_draw(failed, Column::Type, 26, false).text, "-");
        assert_eq!(cell_draw(failed, Column::Favourite, 26, false).text, "");
        assert_eq!(cell_draw(vital, Column::Name, 26, false).colour, CellColour::TextPrimary);
        assert_eq!(cell_draw(&rows[6], Column::Name, 26, false).colour, CellColour::TextSecondary); // hidden
        let sep = cell_draw(&rows[4], Column::Separate, 26, true);
        let cb = sep.checkbox.unwrap();
        assert!(cb.ticked && cb.dim);
        assert_eq!((cb.x, cb.y, cb.size), (10.0, 6.0, 14.0));
        let mut r32 = vital.clone();
        r32.bits = "32".into();
        assert_eq!(cell_draw(&r32, Column::Separate, 26, false).text, "-");
        let st = cell_draw(failed, Column::Status, 26, false);
        assert_eq!((st.text.as_str(), st.dot), ("Failed to load", Some(CellColour::Accent)));
        assert_eq!(row_background(1, false), RowBackground::Alternate);
        assert_eq!(row_background(1, true), RowBackground::Selected);
        let items = row_menu_items(vital, RowMenuState { has_id: true, persistent: true, ..Default::default() });
        assert_eq!(items[0].label, "Remove from favourites");
        assert_eq!(items.len(), 6);
        assert!(items[3].label.is_empty()); // separator
        let failed_items = row_menu_items(failed, RowMenuState { has_id: false, failed: true, persistent: true, ..Default::default() });
        assert_eq!(failed_items[0].label, "Try again (scan this file now)");
        assert!(failed_items[0].enabled);
    }

    #[test]
    fn scan_widgets_layout_and_type_ahead() {
        let running = ScanStateInfo { running: true, progress: 0.5, file: "A.vst3".into(), finished: 0, found: 0 };
        let w = scan_widgets(&running, true);
        assert!(w.progress_visible && w.stop_enabled && !w.scan_new_enabled);
        assert_eq!(w.status_text, "Scanning: A.vst3");
        let done = scan_widgets(&ScanStateInfo { finished: 2, found: 1, ..Default::default() }, true);
        assert_eq!(done.status_text, "Last scan: 1 new plugin.");
        assert!(!done.progress_visible && done.scan_new_enabled);
        let idle = scan_widgets(&ScanStateInfo::default(), false);
        assert!(!idle.scan_new_enabled && idle.status_text.contains("examined in a separate process"));
        assert!(can_start_scan(true, false) && !can_start_scan(true, true) && !can_start_scan(false, false));
        let mut poll = ScanPoll::default();
        assert!(!poll.poll(&running));
        for _ in 0..6 {
            assert!(!poll.poll(&running));
        }
        assert!(poll.poll(&running)); // 8th tick
        assert!(poll.poll(&ScanStateInfo { finished: 3, ..Default::default() }));

        let lay = manager_layout(1040, 600, true);
        assert_eq!(lay.search.w, 300.min((1040 - 28) / 3));
        assert_eq!(lay.filters[0].x, lay.search.x + lay.search.w + 12);
        assert_eq!(lay.filters[5].x + 90, lay.filters[0].x + 540);
        assert_eq!(lay.table.y, 12 + 30 + 10);
        assert_eq!(lay.add_file.x + lay.add_file.w, 1040 - 14);
        assert_eq!(lay.progress.unwrap().w, 200);
        assert!(manager_layout(1040, 600, false).progress.is_none());

        // type-ahead: prefix narrows, repeating a letter cycles, pause restarts
        let texts: Vec<String> = ["Vital", "Valhalla", "OTT"].iter().map(|s| s.to_string()).collect();
        let mut ta = TypeAhead::default();
        assert_eq!(ta.typed_char("mgr", 'v', 1000, -1, &texts), 0);
        assert_eq!(ta.typed_char("mgr", 'a', 1100, 0, &texts), 0); // "va": Vital again
        assert_eq!(ta.typed_char("mgr", 'l', 1200, 0, &texts), 1); // "val": Valhalla
        let mut ta = TypeAhead::default();
        assert_eq!(ta.typed_char("mgr", 'v', 1000, 0, &texts), 1); // same letter: next
        assert_eq!(ta.typed_char("mgr", 'v', 5000, 1, &texts), 0); // after the pause: next after 1 wraps to Vital
        assert_eq!(ta.typed_char("mgr", ' ', 5100, -1, &texts), -1); // "v " starts no row
        let mut fresh = TypeAhead::default();
        assert_eq!(fresh.typed_char("mgr", ' ', 100, -1, &texts), -1); // a leading space starts nothing
        assert_eq!(fresh.typed_char("mgr", '\n', 100, -1, &texts), -1); // control characters never jump
    }

    #[test]
    fn table_interactions() {
        assert_eq!(click_action(Column::Favourite, false), RowAction::ToggleFavourite);
        assert_eq!(click_action(Column::Separate, false), RowAction::ToggleSeparate);
        assert_eq!(click_action(Column::Hidden, false), RowAction::ToggleHidden);
        assert_eq!(click_action(Column::Name, false), RowAction::None);
        // a right click always opens the row menu
        for c in [Column::Name, Column::Favourite, Column::File] {
            assert_eq!(click_action(c, true), RowAction::SelectAndMenu);
        }
        assert_eq!(double_click_action(Column::Name), RowAction::ToggleFavourite);
        assert_eq!(double_click_action(Column::Status), RowAction::ToggleFavourite);
        assert_eq!(double_click_action(Column::Favourite), RowAction::None);
        assert_eq!(double_click_action(Column::Separate), RowAction::None);
        assert_eq!(double_click_action(Column::Hidden), RowAction::None);

        let failed = RowMenuState { has_id: true, failed: true, persistent: true, scan_running: false, file_is_absolute_and_exists: true };
        let menu = row_menu(failed);
        assert!(menu.favourite && menu.hide && menu.try_again && menu.remove && menu.show_in_folder && menu.copy_path);
        assert!(try_again_enabled(failed));
        assert!(!try_again_enabled(RowMenuState { scan_running: true, ..failed }));
        assert!(!try_again_enabled(RowMenuState { persistent: false, ..failed }));

        let blacklisted = RowMenuState { has_id: false, failed: true, persistent: true, scan_running: false, file_is_absolute_and_exists: false };
        let menu = row_menu(blacklisted);
        assert!(!menu.favourite && !menu.hide && menu.try_again);
        assert!(!menu.show_in_folder && menu.copy_path);

        assert_eq!(tooltip_kind(Column::Favourite, PluginStatus::Ok), TooltipKind::Favourite);
        assert_eq!(tooltip_kind(Column::Status, PluginStatus::Failed), TooltipKind::FailedScan);
        assert_eq!(tooltip_kind(Column::Status, PluginStatus::Ok), TooltipKind::File);
        assert_eq!(tooltip_kind(Column::File, PluginStatus::Failed), TooltipKind::File);
    }
}

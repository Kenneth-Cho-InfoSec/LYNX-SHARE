//! The Settings window's panel model: its tab order, the reset bar's state machine and the theme
//! page's preset decisions. Port of the pure logic of `src/ui/SettingsDialog.cpp` and
//! `src/ui/ThemeSettings.cpp`; the JUCE components are the host.

use lynx_platform::theme_palette::Spec;

pub const FIND_HEIGHT: i32 = 36;
/// The pages in tab order: FL's order, then LYNX's own after a gap.
pub const TAB_ORDER: [super::settings::SettingsPage; 9] = [
    super::settings::SettingsPage::Midi,
    super::settings::SettingsPage::Audio,
    super::settings::SettingsPage::General,
    super::settings::SettingsPage::Files,
    super::settings::SettingsPage::Theme,
    super::settings::SettingsPage::Project,
    super::settings::SettingsPage::Info,
    super::settings::SettingsPage::Link,
    super::settings::SettingsPage::Extras,
];
/// The first tab that is LYNX's own (after the gap).
pub const FIRST_OWN_TAB: i32 = 7;

pub fn page_at(tab: i32) -> Option<super::settings::SettingsPage> {
    usize::try_from(tab).ok().and_then(|i| TAB_ORDER.get(i)).copied()
}

pub fn index_of(page: super::settings::SettingsPage) -> i32 {
    TAB_ORDER.iter().position(|p| *p == page).map(|i| i as i32).unwrap_or(-1)
}

/// The page the tabs show; Audio when the index is out of range.
pub fn current_page(tab: i32) -> super::settings::SettingsPage {
    page_at(tab).unwrap_or(super::settings::SettingsPage::Audio)
}

// --- the reset bar ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetState {
    Idle,
    Confirm,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetButton {
    Reset,
    Confirm,
    Cancel,
    Undo,
}

/// The bar at the bottom of the Settings window: "Reset this page", then "Reset the <page> page to its
/// defaults? [Reset] [Cancel]", then "<page>: back at the defaults. [Undo]" for 12 s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetBarModel {
    pub state: ResetState,
    pub page: super::settings::SettingsPage,
    pub can_reset: bool,
    pub keeps: String,
}

impl ResetBarModel {
    pub fn new(page: super::settings::SettingsPage, can_reset: bool, keeps: &str) -> Self {
        ResetBarModel { state: ResetState::Idle, page, can_reset, keeps: keeps.to_string() }
    }

    pub fn show(&mut self, state: ResetState) {
        self.state = state;
    }

    /// The "Reset this page" button: only when the page can be reset.
    pub fn begin_confirm(&mut self) {
        if self.state == ResetState::Idle && self.can_reset {
            self.state = ResetState::Confirm;
        }
    }

    pub fn cancel(&mut self) {
        self.state = ResetState::Idle;
    }

    /// "Reset": done when the host reset something, else back to the button.
    pub fn confirm(&mut self, reset_ok: bool) {
        if self.state == ResetState::Confirm {
            self.state = if reset_ok { ResetState::Done } else { ResetState::Idle };
        }
    }

    /// The Undo offer: back to the button (the host undoes when it was shown).
    pub fn undo(&mut self) {
        self.state = ResetState::Idle;
    }

    /// The 12 s Undo offer ended.
    pub fn timeout(&mut self) {
        self.state = ResetState::Idle;
    }

    /// The page shown changed: back to the button.
    pub fn page_changed(&mut self, page: super::settings::SettingsPage, can_reset: bool, keeps: &str) {
        self.page = page;
        self.can_reset = can_reset;
        self.keeps = keeps.to_string();
        self.state = ResetState::Idle;
    }

    pub fn primary_button(&self) -> Option<ResetButton> {
        match self.state {
            ResetState::Idle => Some(ResetButton::Reset),
            ResetState::Confirm => Some(ResetButton::Confirm),
            ResetState::Done => Some(ResetButton::Undo),
        }
    }

    pub fn secondary_button(&self) -> Option<ResetButton> {
        (self.state == ResetState::Confirm).then_some(ResetButton::Cancel)
    }

    /// The line beside the buttons (none at the button).
    pub fn line_text(&self) -> Option<String> {
        match self.state {
            ResetState::Idle => None,
            ResetState::Confirm => Some(format!("Reset the {} page to its defaults?", self.page.name())),
            ResetState::Done => Some(format!("{}: back at the defaults.", self.page.name())),
        }
    }

    /// The line's tooltip: what the reset keeps.
    pub fn line_tooltip(&self) -> &str {
        &self.keeps
    }

    pub fn reset_tooltip(&self) -> String {
        let lead = if self.can_reset { "Put this page's options back at their defaults. " } else { "Nothing on this page to reset. " };
        format!("{lead}{}", self.keeps)
    }

    /// How much of the bottom row the bar takes (the find bar keeps the rest).
    pub fn width(&self, bottom_width: i32) -> i32 {
        match self.state {
            ResetState::Idle => 150,
            _ => (bottom_width - 260).min(470),
        }
    }
}

/// The reset bar's placed parts (`ResetBar::resized`): the buttons of the state shown and its line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResetBarRects {
    pub reset: Option<crate::dialogs::Rect>,
    pub confirm: Option<crate::dialogs::Rect>,
    pub cancel: Option<crate::dialogs::Rect>,
    pub undo: Option<crate::dialogs::Rect>,
    pub line: Option<crate::dialogs::Rect>,
}

/// Places the reset bar in `width` x `height`: idle has the reset button at the right, confirm
/// Cancel / Reset and the line, done Undo and the line. `text_widths` are the four buttons' text
/// widths (Reset this page, Reset, Cancel, Undo); each button is 22 px wider.
pub fn reset_bar_layout(width: i32, height: i32, state: ResetState, text_widths: [i32; 4]) -> ResetBarRects {
    use crate::dialogs::Rect;
    let mut r = Rect { x: 0, y: 6, w: width, h: height - 11 };
    let button = |i: usize| text_widths[i] + 22;
    let take_right = |r: &mut Rect, w: i32| {
        let w = w.min(r.w).max(0);
        let out = Rect { x: r.x + r.w - w, y: r.y, w, h: r.h };
        r.w -= w;
        out
    };
    let mut out = ResetBarRects::default();
    match state {
        ResetState::Idle => out.reset = Some(take_right(&mut r, button(0))),
        ResetState::Confirm => {
            out.cancel = Some(take_right(&mut r, button(2)));
            r.w -= 6;
            out.confirm = Some(take_right(&mut r, button(1)));
            r.w -= 8;
            out.line = Some(r);
        }
        ResetState::Done => {
            out.undo = Some(take_right(&mut r, button(3)));
            r.w -= 8;
            out.line = Some(r);
        }
    }
    out
}

/// What the Settings panel's reset asks the app to put back, and undoes later.
pub trait SettingsHost {
    fn reset_general(&mut self) -> bool;
    fn reset_audio(&mut self) -> bool;
    fn reset_midi(&mut self) -> bool;
    fn reset_theme(&mut self) -> bool;
    fn reset_link(&mut self) -> bool;
    fn reset_extras(&mut self) -> bool;
    /// Puts a reset back (the Undo offer).
    fn undo_reset(&mut self, page: super::settings::SettingsPage);
}

/// Runs the page's reset; false when nothing was done (the pages with no reset).
pub fn reset_page(host: &mut impl SettingsHost, page: super::settings::SettingsPage) -> bool {
    use super::settings::SettingsPage as P;
    match page {
        P::General => host.reset_general(),
        P::Audio => host.reset_audio(),
        P::Midi => host.reset_midi(),
        P::Theme => host.reset_theme(),
        P::Link => host.reset_link(),
        P::Extras => host.reset_extras(),
        P::Files | P::Project | P::Info => false,
    }
}

/// The bar's Confirm button: resets through the host and remembers the page for Undo.
pub fn confirm_reset(bar: &mut ResetBarModel, host: &mut impl SettingsHost, undo_page: &mut Option<super::settings::SettingsPage>) {
    let ok = reset_page(host, bar.page);
    *undo_page = ok.then_some(bar.page);
    bar.confirm(ok);
}

/// The bar's Undo button.
pub fn undo_reset(bar: &mut ResetBarModel, host: &mut impl SettingsHost, undo_page: &mut Option<super::settings::SettingsPage>) {
    if bar.state != ResetState::Done {
        return;
    }
    if let Some(page) = undo_page.take() {
        host.undo_reset(page);
    }
    bar.undo();
}

// --- the theme page -----------------------------------------------------------------------------

/// A preset row: a built-in theme (no file) or the user's own file.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemePreset {
    pub spec: Spec,
    /// the user's .lynxtheme; None for a built-in
    pub file: Option<String>,
}

/// The theme page's decisions: a change is applied live and saved 600 ms later; a preset replaces the
/// colours, a built-in keeping the workspace image, its fit/opacity/dim, the start-up sound, the menu
/// style, the grid intensity and the Soft look.
#[derive(Clone, Debug)]
pub struct ThemePageModel {
    pub spec: Spec,
    pub chosen: i32,
    /// FL's A | B: the lit version (0 or 1)
    pub active_slot: i32,
    /// the two versions, kept while the page is open
    pub slots: [Spec; 2],
    /// a save is waiting (the page's timer)
    pub save_pending: bool,
    /// a knob's change is waiting for its short timer (then the save timer starts)
    pub soon_pending: bool,
    pub shown_presets: usize,
}

impl ThemePageModel {
    pub fn new(spec: Spec) -> Self {
        ThemePageModel {
            slots: [spec.clone(), spec.clone()],
            spec,
            chosen: -1,
            active_slot: 0,
            save_pending: false,
            soon_pending: false,
            shown_presets: 0,
        }
    }

    /// FL's A / B buttons: the lit version keeps its state, the other one is shown. False when it is
    /// already lit (or there is no such slot).
    pub fn switch_slot(&mut self, slot: usize) -> bool {
        if slot >= self.slots.len() || slot as i32 == self.active_slot {
            return false;
        }
        self.slots[self.active_slot as usize] = self.spec.clone();
        self.active_slot = slot as i32;
        let next = self.slots[slot].clone();
        self.edit(|s| *s = next);
        true
    }

    /// A control's change: applied live, saved a moment later.
    pub fn edit(&mut self, change: impl FnOnce(&mut Spec)) {
        change(&mut self.spec);
        self.save_pending = true;
    }

    /// A knob's change: applied live a moment after the last move, then saved. Its short timer is
    /// [`soon_fired`](Self::soon_fired), not the save timer.
    pub fn edit_soon(&mut self, change: impl FnOnce(&mut Spec)) {
        change(&mut self.spec);
        self.soon_pending = true;
    }

    /// The knob's short timer: the last move is applied and the save timer starts.
    pub fn soon_fired(&mut self) -> bool {
        if !self.soon_pending {
            return false;
        }
        self.soon_pending = false;
        self.save_pending = true;
        true
    }

    /// The timer: save now.
    pub fn flush(&mut self) -> bool {
        if !self.save_pending {
            return false;
        }
        self.save_pending = false;
        true
    }

    /// "Default theme": LYNX's own look.
    pub fn reset(&mut self) {
        self.spec = Spec::default();
        self.save_pending = true;
    }

    /// A preset picked: built-ins keep the workspace image group and the look settings; a user's file
    /// replaces everything. `loaded_user` is the file's parsed theme (None: unreadable, nothing changes).
    pub fn choose_preset(&mut self, preset: &ThemePreset, loaded_user: Option<Spec>) -> bool {
        match &preset.file {
            None => {
                let old = self.spec.clone();
                let mut s = preset.spec.clone();
                s.menu_style = old.menu_style;
                s.soft = old.soft;
                s.grid_intensity = old.grid_intensity;
                s.image = old.image;
                s.fit = old.fit;
                s.image_opacity = old.image_opacity;
                s.dim = old.dim;
                s.startup_sound = old.startup_sound;
                self.spec = s;
                self.save_pending = true;
                true
            }
            Some(_) => match loaded_user {
                Some(s) => {
                    self.spec = s;
                    self.save_pending = true;
                    true
                }
                None => false,
            },
        }
    }

    /// Which preset is ringed (`ThemePage::refresh`): the first built-in matching the accent and
    /// background when nothing was adjusted or dotted; a user's preset equal to the theme wins.
    pub fn matching_preset(&self, presets: &[ThemePreset]) -> i32 {
        let mut chosen = -1;
        for (i, p) in presets.iter().enumerate() {
            if p.file.is_none() {
                if chosen < 0
                    && p.spec.accent == self.spec.accent
                    && p.spec.background == self.spec.background
                    && !self.spec.has_adjustments()
                    && !self.spec.has_dots()
                {
                    chosen = i as i32;
                }
            } else if p.spec == self.spec {
                chosen = i as i32;
            }
        }
        chosen
    }

    pub fn choose_default_look(&self, presets: &[ThemePreset]) -> i32 {
        if self.chosen >= 0 || self.spec.has_adjustments() || self.spec.has_dots() {
            return self.chosen;
        }
        presets
            .iter()
            .position(|p| p.file.is_none() && p.spec.accent == self.spec.accent && p.spec.background == self.spec.background)
            .map(|i| i as i32)
            .unwrap_or(-1)
    }
}

// --- the panel ----------------------------------------------------------------------------------

/// The Settings window: its tabs, the page shown, and how a reset rebuilds the page.
#[derive(Clone, Debug)]
pub struct SettingsPanelModel {
    pub pages: Vec<super::settings::SettingsPage>,
    pub current_tab: i32,
    /// the find bar's room at the bottom right (the reset button)
    pub find_right_inset: i32,
}

impl Default for SettingsPanelModel {
    fn default() -> Self {
        SettingsPanelModel { pages: TAB_ORDER.to_vec(), current_tab: 0, find_right_inset: 0 }
    }
}

/// What rebuilding a page after a reset (or its undo) touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RebuildPlan {
    pub page: super::settings::SettingsPage,
    pub tab: i32,
    /// the find box was showing matches into the old page: clear it
    pub clear_find: bool,
    /// the tab removed and added again at the same index
    pub replace_tab: bool,
    /// the tab shown stays the same
    pub keep_current: i32,
    pub resize_tabs: bool,
}

impl SettingsPanelModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_page(&self) -> super::settings::SettingsPage {
        current_page(self.current_tab)
    }

    pub fn show_page(&mut self, page: super::settings::SettingsPage) -> bool {
        let i = index_of(page);
        if i < 0 {
            return false;
        }
        self.current_tab = i;
        true
    }

    /// The bottom row: the find bar keeps its width, the reset bar takes its share; find loses the
    /// reset bar's room on the right.
    pub fn resized(&mut self, bottom_width: i32, reset: &ResetBarModel) -> (i32, i32) {
        let reset_width = reset.width(bottom_width);
        self.find_right_inset = reset_width;
        (reset_width, bottom_width - reset_width)
    }

    /// A reset (or its undo) made the page again: it is removed and added back where it was, the
    /// find box cleared, the page shown kept.
    pub fn rebuild(&self, page: super::settings::SettingsPage, find_has_matches: bool) -> RebuildPlan {
        RebuildPlan {
            page,
            tab: index_of(page),
            clear_find: find_has_matches,
            replace_tab: true,
            keep_current: self.current_tab,
            resize_tabs: true,
        }
    }

    /// A tab change ends the Undo offer.
    pub fn tab_changed(&self, reset: &mut ResetBarModel, can_reset: bool, keeps: &str) {
        reset.page_changed(self.current_page(), can_reset, keeps);
    }
}

// --- the pages' fields and their enable/disable rules --------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Toggle,
    Choice,
    Number,
    Text,
    Button,
    List,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: &'static str,
    pub kind: FieldKind,
    pub visible: bool,
    pub enabled: bool,
}

impl Field {
    fn new(id: &'static str, kind: FieldKind) -> Self {
        Field { id, kind, visible: true, enabled: true }
    }
    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Macos,
    Linux,
    Other,
}

/// What the rules read: the app's state and the platform, never a widget.
#[derive(Clone, Debug)]
pub struct PageContext {
    pub platform: Platform,
    pub get_general: bool,
    pub set_general: bool,
    pub show_tips_hook: bool,
    pub autosave_minutes: i32,
    pub backup_waits_for_quiet: bool,
    pub interpolation: i32,
    pub interpolation_heavy_from: i32,
    pub persistent: bool,
    pub templates_folder_nonempty: bool,
    pub font_is_default: bool,
    pub new_translation: bool,
    pub device_selected: bool,
    pub device_has_control_panel: bool,
    pub ping_inputs: i32,
    pub midi_input_enabled: bool,
    pub mpe_zone: bool,
    pub master_sync: bool,
    pub selected_link: bool,
    pub midi_links: bool,
    pub running_as_appimage: bool,
    pub appimage_in_menu: bool,
    pub image_set: bool,
    pub selected_folder: bool,
    pub path_nonempty: bool,
}

impl Default for PageContext {
    fn default() -> Self {
        PageContext {
            platform: Platform::Linux,
            get_general: true,
            set_general: true,
            show_tips_hook: true,
            autosave_minutes: 2,
            backup_waits_for_quiet: true,
            interpolation: 4,
            interpolation_heavy_from: 6,
            persistent: true,
            templates_folder_nonempty: true,
            font_is_default: true,
            new_translation: false,
            device_selected: true,
            device_has_control_panel: true,
            ping_inputs: 2,
            midi_input_enabled: true,
            mpe_zone: false,
            master_sync: true,
            selected_link: false,
            midi_links: false,
            running_as_appimage: false,
            appimage_in_menu: false,
            image_set: false,
            selected_folder: false,
            path_nonempty: false,
        }
    }
}

/// Every page's fields in page order, with what is shown and what is enabled.
/// A row or note height at the General page's text size (`Rows::h`): above 100 % it grows with the
/// text, and it never shrinks below its own height.
pub fn scaled_row_height(height: i32, text_size: i32) -> i32 {
    ((height as f32) * (text_size as f32 / 100.0).max(1.0)).round() as i32
}

/// A row placed by [`Rows`]: its caption (on its own line when it is wider than the label column)
/// and the control beside or under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowPlacement {
    pub label: crate::dialogs::Rect,
    pub label_on_own_line: bool,
    pub control: crate::dialogs::Rect,
}

/// The Settings pages' layout cursor (`Rows` in `SettingsPages.cpp`): a column of sections, rows
/// and notes, with the 190 px label column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub area: crate::dialogs::Rect,
    pub y: i32,
}

impl Rows {
    pub const LABEL_WIDTH: i32 = 190;
    pub const ROW_HEIGHT: i32 = 26;
    pub const ROW_GAP: i32 = 5;
    pub const SECTION_HEIGHT: i32 = 24;

    pub fn new(width: i32) -> Self {
        Rows { area: crate::dialogs::Rect { x: 20, y: 14, w: width - 40, h: 100000 }, y: 14 }
    }

    /// A section title, 10 px below the last one unless it is the page's first.
    pub fn section(&mut self, first: bool, text_size: i32) -> crate::dialogs::Rect {
        if !first {
            self.y += 10;
        }
        let r = crate::dialogs::Rect {
            x: self.area.x,
            y: self.y,
            w: self.area.w,
            h: scaled_row_height(Self::SECTION_HEIGHT, text_size),
        };
        self.y += r.h + Self::ROW_GAP;
        r
    }

    /// A full-width row.
    pub fn full(&mut self, height: i32, text_size: i32) -> crate::dialogs::Rect {
        let height = scaled_row_height(height, text_size);
        let r = crate::dialogs::Rect { x: self.area.x, y: self.y, w: self.area.w, h: height };
        self.y += height + Self::ROW_GAP;
        r
    }

    /// A row past the label column.
    pub fn indented(&mut self, height: i32, text_size: i32) -> crate::dialogs::Rect {
        let height = scaled_row_height(height, text_size);
        let r = crate::dialogs::Rect {
            x: self.area.x + Self::LABEL_WIDTH,
            y: self.y,
            w: self.area.w - Self::LABEL_WIDTH,
            h: height,
        };
        self.y += height + Self::ROW_GAP;
        r
    }

    /// A caption and its control (`control_width` 0: to the right edge). A caption wider than the
    /// label column takes a line of its own above the control.
    pub fn row(&mut self, caption_wider_than_label: bool, control_width: i32, height: i32, text_size: i32) -> RowPlacement {
        let height = scaled_row_height(height, text_size);
        let (label, label_on_own_line) = if caption_wider_than_label {
            let r = crate::dialogs::Rect {
                x: self.area.x,
                y: self.y,
                w: self.area.w,
                h: scaled_row_height(18, text_size),
            };
            self.y += r.h;
            (r, true)
        } else {
            (crate::dialogs::Rect { x: self.area.x, y: self.y, w: Self::LABEL_WIDTH, h: height }, false)
        };
        let control = crate::dialogs::Rect {
            x: self.area.x + Self::LABEL_WIDTH,
            y: self.y,
            w: if control_width > 0 { control_width } else { self.area.w - Self::LABEL_WIDTH },
            h: height,
        };
        self.y += height + Self::ROW_GAP;
        RowPlacement { label, label_on_own_line, control }
    }

    /// A note under a control (`indentedNote`): as tall as its text needs at the width it gets,
    /// at least `min_height`. At the standard text size a note that still fits keeps the plain row.
    /// `text_height_at` measures the wrapped text's height at a width.
    #[allow(clippy::too_many_arguments)]
    pub fn indented_note(
        &mut self,
        min_height: i32,
        indent: bool,
        border_left_right: i32,
        border_top_bottom: i32,
        text_size: i32,
        text_height_at: impl FnOnce(i32) -> f64,
    ) -> crate::dialogs::Rect {
        let left = if indent { Self::LABEL_WIDTH } else { 0 };
        let width = self.area.w - left;
        let needed = text_height_at((width - border_left_right).max(40)).ceil() as i32 + border_top_bottom + 2;
        if text_size <= 100 && needed <= scaled_row_height(min_height, text_size) + 6 {
            return if indent { self.indented(min_height, text_size) } else { self.full(min_height, text_size) };
        }
        let r = crate::dialogs::Rect {
            x: self.area.x + left,
            y: self.y,
            w: width,
            h: scaled_row_height(min_height, text_size).max(needed),
        };
        self.y += r.h + Self::ROW_GAP;
        r
    }

    /// A note as tall as its word-wrapped text needs (`note`), never less than `min_height`, moved
    /// up by `lift`. `layout_height_at` measures the laid-out text's height at a width.
    #[allow(clippy::too_many_arguments)]
    pub fn note(
        &mut self,
        min_height: i32,
        lift: i32,
        indent: bool,
        border_left_right: i32,
        border_top_bottom: i32,
        text_size: i32,
        layout_height_at: impl FnOnce(i32) -> f64,
    ) -> crate::dialogs::Rect {
        let left = if indent { Self::LABEL_WIDTH } else { 0 };
        let height = scaled_row_height(min_height, text_size)
            .max(layout_height_at((self.area.w - left - border_left_right).max(1)).ceil() as i32 + border_top_bottom + 1);
        let r = crate::dialogs::Rect { x: self.area.x + left, y: self.y, w: self.area.w - left, h: height };
        self.y += height + Self::ROW_GAP;
        crate::dialogs::Rect { y: r.y - lift, ..r }
    }

    /// The page's height: the last row's end and the 14 px bottom margin.
    pub fn bottom(&self) -> i32 {
        self.y + 14
    }
}

/// The width a note gets when its lines are counted (`ExtrasPage::linesOf`): the label's width
/// minus its borders and 2, at least 8 taken off, and at least 40 left.
pub fn extras_note_width(width: i32, label_border_left_right: i32) -> i32 {
    (width - (label_border_left_right + 2).max(8)).max(40)
}

/// The line count of an Extras note: the host lays the text out at [`extras_note_width`], at least 1.
pub fn extras_note_lines(width: i32, label_border_left_right: i32, lines_at: impl FnOnce(i32) -> i32) -> i32 {
    lines_at(extras_note_width(width, label_border_left_right)).max(1)
}

/// An Extras button's width (`ExtrasPage::widthOf`): its text plus 28, at least 90 and at most the
/// 420 row height at the text size.
pub fn extras_button_width(measured_text: i32, text_size: i32) -> i32 {
    (measured_text + 28).clamp(90, scaled_row_height(420, text_size))
}

/// The Audio page's name for a driver type (`AudioPage::driverDisplayName`): the friendly name,
/// or the type's own name when it is not a known one.
pub fn driver_display_name(type_name: &str) -> String {
    use lynx_core::preferences::{driver_kind, DriverKind};
    match driver_kind(type_name) {
        DriverKind::WasapiShared => "Windows Audio (shared)".into(),
        DriverKind::WasapiLowLatency => "Windows Audio (shared, low-latency period)".into(),
        DriverKind::WasapiExclusive => "Windows Audio (exclusive, lowest latency)".into(),
        DriverKind::DirectSound => "DirectSound (legacy)".into(),
        DriverKind::Asio => "ASIO".into(),
        DriverKind::LynxAsio => "LYNX ASIO (built in)".into(),
        DriverKind::CoreAudio => "Core Audio".into(),
        DriverKind::Alsa => "ALSA".into(),
        DriverKind::Jack => "JACK / PipeWire".into(),
        DriverKind::Pipewire => "PipeWire (native)".into(),
        DriverKind::Other => type_name.to_string(),
    }
}

/// What the Audio page knows about the selected device when it explains a driver.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DriverDevice {
    pub has_device: bool,
    pub sample_rate: f64,
    pub default_buffer_size: i32,
    pub available_buffer_sizes: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DriverFacts {
    pub device: DriverDevice,
    /// the Store build (its package folder moves with every update)
    pub packaged: bool,
}

/// What the selected driver type does (`AudioPage::driverExplanation`), and for shared mode the
/// period this device mixes at. Empty for a type LYNX does not know.
pub fn driver_explanation(type_name: &str, facts: &DriverFacts) -> String {
    use lynx_core::preferences::{buffer_latency_ms, driver_kind, DriverKind};
    let device = facts.device;
    let rate = if device.has_device && device.sample_rate > 0.0 { device.sample_rate } else { 48000.0 };
    let period = if device.has_device { device.default_buffer_size } else { 0 };
    let ms = |samples: i32| format!("{:.1}", buffer_latency_ms(samples, rate));
    match driver_kind(type_name) {
        DriverKind::WasapiShared => format!(
            "Other programs keep their sound. Windows mixes every program in steps of {} ms on this device, so the buffer cannot go below that. For lower latency choose the exclusive mode or an ASIO driver.",
            ms(if period > 0 { period } else { 480 })
        ),
        DriverKind::WasapiLowLatency => {
            if period > 0 && device.has_device && device.available_buffer_sizes <= 1 {
                format!(
                    "This device does not support a shorter period in shared mode (it stays at {} ms). Use the exclusive mode or an ASIO driver for lower latency.",
                    ms(period)
                )
            } else {
                "Shared like the normal mode, but asks Windows for a shorter mixing period. Only some drivers support it.".into()
            }
        }
        DriverKind::WasapiExclusive => "LYNX SHARE uses the device alone: the lowest latency without ASIO, but other programs go silent while LYNX SHARE plays.".into(),
        DriverKind::DirectSound => "Old Windows audio path with high latency. Use it only when the others fail.".into(),
        DriverKind::Asio => "Low-latency drivers. LYNX ASIO, FL Studio ASIO and ASIO4ALL work with any device; a manufacturer's ASIO driver works with its own device.".into(),
        DriverKind::LynxAsio => {
            if facts.packaged {
                "LYNX SHARE's own ASIO driver, with any device: playback and recording (microphone) at low latency. \"Driver settings...\" chooses shared or exclusive mode, the output and input devices and shows the latency. To use it in other programs, install LYNX SHARE from lynx-share.com (the installer registers it).".into()
            } else {
                "LYNX SHARE's own ASIO driver, with any device: playback and recording (microphone) at low latency. \"Driver settings...\" chooses shared or exclusive mode, the output and input devices and shows the latency. For other programs, run \"Register LYNX ASIO\" in LYNX SHARE's folder once.".into()
            }
        }
        DriverKind::CoreAudio => "macOS's own audio system: low latency with any device, shared with other programs.".into(),
        DriverKind::Alsa => "Talks to the sound card directly. Choose \"default\" or \"pipewire\" to share the device with other programs; a \"hw:\" device gives the lowest latency but takes the card for LYNX SHARE alone.".into(),
        DriverKind::Jack => "Low latency, shared with other programs and routable. On current distributions PipeWire answers as JACK (package pipewire-jack); otherwise start a JACK server first.".into(),
        DriverKind::Pipewire => "LYNX SHARE talks to PipeWire directly: low latency, shared with other programs. \"System default\" follows the output chosen in the system's sound settings (also when a device is plugged in or removed); LYNX SHARE appears as \"LYNX\" in pw-link, qpwgraph or Helvum.".into(),
        DriverKind::Other => String::new(),
    }
}

pub fn page_fields(page: super::settings::SettingsPage, ctx: &PageContext) -> Vec<Field> {
    use super::settings::SettingsPage as P;
    use FieldKind::*;
    let windows = ctx.platform == Platform::Windows;
    let mac = ctx.platform == Platform::Macos;
    match page {
        P::Project => vec![
            Field::new("tempo", Number),
            Field::new("timeSignature", Choice),
            Field::new("swing", Number),
            Field::new("masterPitch", Number),
            Field::new("crossfades", Toggle),
            Field::new("linkTracks", Toggle),
        ],
        P::Info => vec![
            Field::new("title", Text),
            Field::new("author", Text),
            Field::new("genre", Text),
            Field::new("webLink", Text),
            Field::new("comments", Text),
        ],
        P::Files => vec![
            Field::new("sampleFolders", List),
            Field::new("browserFolders", List),
            Field::new("pluginFolders", List),
            Field::new("removeFolder", Button).enabled(ctx.selected_folder),
            Field::new("clearPath", Button).enabled(ctx.path_nonempty),
            Field::new("resetTemplates", Button).enabled(ctx.persistent && ctx.templates_folder_nonempty),
        ],
        P::General => vec![
            Field::new("remoteControl", Toggle).enabled(ctx.set_general),
            Field::new("language", Choice),
            Field::new("translationLink", Button).visible(ctx.new_translation),
            Field::new("fontReset", Button).enabled(!ctx.font_is_default),
            Field::new("macMenuBar", Choice).visible(mac),
            Field::new("gpuRendering", Toggle).visible(windows),
            Field::new("editorsInMainWindow", Toggle).visible(windows),
            Field::new("menuEntry", Toggle).visible(ctx.running_as_appimage && !ctx.appimage_in_menu),
            Field::new("autosaveKeep", Choice).enabled(ctx.autosave_minutes > 0),
            Field::new("backupLongestWait", Choice).enabled(ctx.backup_waits_for_quiet),
            Field::new("showTips", Toggle).enabled(ctx.show_tips_hook),
            Field::new("templateReset", Button).enabled(ctx.persistent && ctx.templates_folder_nonempty),
        ],
        P::Audio => vec![
            Field::new("devicePanel", Button).enabled(ctx.device_selected && ctx.device_has_control_panel),
            Field::new("deviceTest", Button).enabled(ctx.device_selected),
            Field::new("measureLatency", Button).enabled(ctx.ping_inputs > 0),
            Field::new("resamplingQuality", Choice),
            Field::new("resamplingNote", Note).visible(ctx.interpolation >= ctx.interpolation_heavy_from),
            Field::new("multithreadGenerators", Toggle),
            Field::new("multithreadMixer", Toggle),
            Field::new("smartDisable", Toggle),
            Field::new("autoCloseDevice", Toggle),
        ],
        P::Midi => vec![
            Field::new("inputs", List),
            Field::new("inputControls", Toggle).enabled(ctx.midi_input_enabled),
            Field::new("mpeZone", Toggle).visible(ctx.mpe_zone),
            Field::new("masterSyncType", Choice).enabled(ctx.master_sync),
            Field::new("masterSyncOffset", Number).enabled(ctx.master_sync),
            Field::new("removeLink", Button).enabled(ctx.selected_link),
            Field::new("removeAllLinks", Button).enabled(ctx.midi_links),
        ],
        P::Theme => vec![
            Field::new("presetGrid", List),
            Field::new("importTheme", Button),
            Field::new("exportTheme", Button),
            Field::new("savePreset", Button),
            Field::new("defaultTheme", Button),
            Field::new("accentWell", Button),
            Field::new("backgroundWell", Button),
            Field::new("workspaceWell", Button),
            Field::new("dots", List),
            Field::new("imageChoose", Button),
            Field::new("imageRemove", Button).enabled(ctx.image_set),
        ],
        P::Link => vec![
            Field::new("linkEnabled", Toggle),
            Field::new("showLinkToggle", Toggle),
            Field::new("startStopSync", Toggle),
            Field::new("linkStatus", Note),
        ],
        P::Extras => vec![
            Field::new("flExact", Button),
            Field::new("recommended", Button),
            Field::new("extrasState", Note),
            Field::new("extraSwitches", List),
        ],
    }
}



use lynx_platform::theme_palette::DOT_COUNT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellId {
    Accent,
    Background,
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColourWell {
    pub id: WellId,
    pub colour: u32,
    pub note: String,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotWell {
    pub index: usize,
    pub id: &'static str,
    pub colour: u32,
    /// no colour of the user's own: the theme derives it
    pub automatic: bool,
    pub selected: bool,
}

fn dot_id(i: usize) -> &'static str {
    match i {
        0 => "selection",
        1 => "highlight",
        2 => "mute",
        3 => "option",
        4 => "steps",
        5 => "meters",
        6 => "waves",
        7 => "text",
        _ => "tracks",
    }
}

/// The theme page's data: the three colour wells, FL's dots, the preset grid and the drag.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemePageData {
    pub wells: Vec<ColourWell>,
    pub dots: Vec<DotWell>,
    pub selected_well: Option<WellId>,
    pub selected_dot: Option<usize>,
    pub grid: PresetGrid,
    pub drag: DragState,
}

impl ThemePageData {
    pub fn new(spec: &Spec, preset_count: usize) -> Self {
        let note = |c: u32| lynx_platform::theme_palette::to_hex(c);
        ThemePageData {
            wells: vec![
                ColourWell { id: WellId::Accent, colour: spec.accent, note: note(spec.accent), selected: false },
                ColourWell { id: WellId::Background, colour: spec.background, note: note(spec.background), selected: false },
                ColourWell { id: WellId::Workspace, colour: spec.workspace, note: if spec.workspace == 0 { "auto".into() } else { note(spec.workspace) }, selected: false },
            ],
            dots: (0..DOT_COUNT)
                .map(|i| DotWell { index: i, id: dot_id(i), colour: spec.dots[i], automatic: spec.dots[i] == 0, selected: false })
                .collect(),
            selected_well: None,
            selected_dot: None,
            grid: PresetGrid { items: preset_count, chosen: -1, hovered: -1 },
            drag: DragState::default(),
        }
    }

    /// Picking a well clears the dot and the other wells.
    pub fn select_well(&mut self, id: WellId) {
        self.selected_well = Some(id);
        self.selected_dot = None;
        for w in &mut self.wells {
            w.selected = w.id == id;
        }
        for d in &mut self.dots {
            d.selected = false;
        }
    }

    /// Picking a dot clears the wells.
    pub fn select_dot(&mut self, index: usize) {
        if index >= self.dots.len() {
            return;
        }
        self.selected_dot = Some(index);
        self.selected_well = None;
        for w in &mut self.wells {
            w.selected = false;
        }
        for d in &mut self.dots {
            d.selected = d.index == index;
        }
    }

    pub fn set_well_colour(&mut self, id: WellId, colour: u32) {
        if let Some(w) = self.wells.iter_mut().find(|w| w.id == id) {
            w.colour = colour;
            w.note = if id == WellId::Workspace && colour == 0 {
                "auto".into()
            } else {
                lynx_platform::theme_palette::to_hex(colour)
            };
        }
    }

    /// A dot's colour: Some is the user's, None goes back to automatic.
    pub fn set_dot_colour(&mut self, index: usize, colour: Option<u32>) {
        if let Some(d) = self.dots.iter_mut().find(|d| d.index == index) {
            d.colour = colour.unwrap_or(0);
            d.automatic = colour.is_none() || colour == Some(0);
        }
    }

    /// The spec the page's controls now describe (the wells and the dots over `base`).
    pub fn apply_to(&self, base: &Spec) -> Spec {
        let mut s = base.clone();
        for w in &self.wells {
            match w.id {
                WellId::Accent => s.accent = w.colour,
                WellId::Background => s.background = w.colour,
                WellId::Workspace => s.workspace = w.colour,
            }
        }
        for d in &self.dots {
            s.dots[d.index] = d.colour;
        }
        s
    }
}

/// FL's three columns of preset thumbnails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetGrid {
    pub items: usize,
    pub chosen: i32,
    pub hovered: i32,
}

impl Default for PresetGrid {
    fn default() -> Self {
        PresetGrid { items: 0, chosen: -1, hovered: -1 }
    }
}

impl PresetGrid {
    pub const COLUMNS: i32 = 3;
    pub const GAP: i32 = 12;
    pub const NAME_HEIGHT: i32 = 20;
    pub const FRAME: i32 = 2;

    pub fn thumb_width(width: i32) -> i32 {
        (width - 2 * Self::FRAME - (Self::COLUMNS - 1) * Self::GAP) / Self::COLUMNS
    }

    /// FL's 184 x 104 thumbnail.
    pub fn thumb_height(width: i32) -> i32 {
        Self::thumb_width(width) * 104 / 184
    }

    pub fn height_for(&self, width: i32) -> i32 {
        let rows = (self.items as i32 + Self::COLUMNS - 1) / Self::COLUMNS;
        rows * (Self::thumb_height(width) + Self::NAME_HEIGHT + Self::GAP)
    }

    pub fn cell_of(&self, i: usize, width: i32) -> crate::dialogs::Rect {
        let w = Self::thumb_width(width);
        let h = Self::thumb_height(width) + Self::NAME_HEIGHT;
        let i = i as i32;
        crate::dialogs::Rect {
            x: Self::FRAME + (i % Self::COLUMNS) * (w + Self::GAP),
            y: (i / Self::COLUMNS) * (h + Self::GAP) + Self::FRAME,
            w,
            h,
        }
    }

    pub fn index_at(&self, x: i32, y: i32, width: i32) -> i32 {
        for i in 0..self.items {
            let c = self.cell_of(i, width);
            if x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h {
                return i as i32;
            }
        }
        -1
    }

    /// The mouse moved: true when the hovered cell changed.
    pub fn hover(&mut self, x: i32, y: i32, width: i32) -> bool {
        let i = self.index_at(x, y, width);
        if i != self.hovered {
            self.hovered = i;
            true
        } else {
            false
        }
    }

    /// A click on a cell (the caller checks it was a click, not a drag): the item picked.
    pub fn pick(&mut self, x: i32, y: i32, width: i32) -> Option<usize> {
        let i = self.index_at(x, y, width);
        if i >= 0 {
            self.chosen = i;
            Some(i as usize)
        } else {
            None
        }
    }
}

/// A press, its movement and its end: a drag starts once it moved 3 px.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragState {
    pub active: bool,
    pub start: (i32, i32),
    pub last: (i32, i32),
    pub delta: (i32, i32),
}

impl DragState {
    pub const THRESHOLD: i32 = 3;

    pub fn begin(&mut self, x: i32, y: i32) {
        *self = DragState { active: false, start: (x, y), last: (x, y), delta: (0, 0) };
    }

    /// True once the movement is a drag (the first time it crosses the threshold).
    pub fn update(&mut self, x: i32, y: i32) -> bool {
        self.last = (x, y);
        self.delta = (x - self.start.0, y - self.start.1);
        if !self.active && self.delta.0.abs().max(self.delta.1.abs()) >= Self::THRESHOLD {
            self.active = true;
            return true;
        }
        false
    }

    pub fn end(&mut self) {
        self.active = false;
    }
}

// --- the theme page's painting data -----------------------------------------------------------------

/// A rectangle in the painting maths of the theme page (wells, dots, thumbnails), as floats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloatRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FloatRect {
    pub fn expanded(&self, by: f32) -> Self {
        FloatRect { x: self.x - by, y: self.y - by, w: self.w + 2.0 * by, h: self.h + 2.0 * by }
    }
}

/// The theme colours that live outside the palette (Theme.h).
pub const COLOUR_INFO: u32 = 0xff6ea8fe;
pub const COLOUR_METER_LOW: u32 = 0xff3ddc84;
pub const COLOUR_AUDIO_CLIP: u32 = 0xff5a87b8;

/// The colour a dot shows: the user's own, else the one the theme draws with (`dotColour`).
pub fn dot_well_colour(spec: &Spec, palette: &lynx_platform::theme_palette::Palette, i: usize) -> u32 {
    if let Some(own) = spec.dots.get(i).copied().filter(|c| *c != 0) {
        return own | 0xff00_0000;
    }
    match i {
        0 => palette.accent,
        1 => palette.accent_hover,
        2 => palette.text_disabled,
        3 => COLOUR_INFO,
        4 => palette.accent,
        5 => COLOUR_METER_LOW,
        6 => COLOUR_AUDIO_CLIP,
        7 => palette.text_primary,
        _ => lynx_platform::theme_palette::default_track_colour(spec),
    }
}

/// The theme colours that are drawing colours, not palette tokens (`applyDrawingDots`): what
/// `Option`, `Steps`, `Meters`, `Waves`, `Selection` and `Tracks` resolve to, and the meter
/// thresholds. A dot of 0 keeps the built-in colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingColours {
    pub info: u32,
    pub meter_low: u32,
    pub audio_clip: u32,
    pub step_on: u32,
    pub selection: u32,
    pub default_track: u32,
    pub meter_zones_own: bool,
    pub meter_yellow_db: f32,
    pub meter_red_db: f32,
}

/// `applyDrawingDots`: the dots over the built-in colours, the track colour, and the meter
/// thresholds (red at least 1 dB over yellow).
pub fn drawing_colours(spec: &Spec, palette: &lynx_platform::theme_palette::Palette) -> DrawingColours {
    use lynx_platform::theme_palette::Dot;
    let dot = |d: Dot| dot_well_colour(spec, palette, d as usize);
    DrawingColours {
        info: dot(Dot::Option),
        meter_low: dot(Dot::Meters),
        audio_clip: dot(Dot::Waves),
        step_on: dot(Dot::Steps),
        selection: dot(Dot::Selection),
        default_track: dot(Dot::Tracks),
        meter_zones_own: spec.meter_zones,
        meter_yellow_db: spec.meter_yellow_db,
        meter_red_db: spec.meter_red_db.max(spec.meter_yellow_db + 1.0),
    }
}

/// Which background a colour well paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellBg {
    Selected,
    Hover,
    Normal,
}

/// `ColourWell::paintButton` as data: the background, the accent frame when selected, the swatch,
/// and the label/note rectangles (label bold on the top half, the note (or hex) under it).
#[derive(Clone, Debug, PartialEq)]
pub struct WellPaint {
    pub bg: WellBg,
    pub accent_frame: bool,
    pub swatch: crate::dialogs::Rect,
    pub label: crate::dialogs::Rect,
    pub note: crate::dialogs::Rect,
    pub note_text: String,
}

pub fn well_paint(well: &ColourWell, bounds: crate::dialogs::Rect, hover: bool) -> WellPaint {
    let bg = if well.selected {
        WellBg::Selected
    } else if hover {
        WellBg::Hover
    } else {
        WellBg::Normal
    };
    let inner = crate::dialogs::Rect { x: bounds.x + 8, y: bounds.y + 6, w: (bounds.w - 16).max(0), h: (bounds.h - 12).max(0) };
    let swatch = crate::dialogs::Rect { x: inner.x, y: inner.y, w: inner.h, h: inner.h };
    let rest = crate::dialogs::Rect { x: inner.x + inner.h + 8, y: inner.y, w: (inner.w - inner.h - 8).max(0), h: inner.h };
    let label = crate::dialogs::Rect { x: rest.x, y: rest.y, w: rest.w, h: rest.h / 2 };
    let note = crate::dialogs::Rect { x: rest.x, y: rest.y + rest.h / 2, w: rest.w, h: rest.h - rest.h / 2 };
    WellPaint {
        bg,
        accent_frame: well.selected,
        swatch,
        label,
        note,
        note_text: if well.note.is_empty() { lynx_platform::theme_palette::to_hex(well.colour) } else { well.note.clone() },
    }
}

/// The ring a dot paints around itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DotRing {
    pub expand: f32,
    /// 2 px for the chosen dot, 1 px on hover
    pub width: f32,
    /// the accent for the chosen dot, the secondary text colour on hover
    pub accent: bool,
}

/// `DotButton::paintButton` as data: the Ø31 circle 4.5 px from the top (so the chosen ring is not
/// cut off), its optional ring, and the label below; the label is bold for a colour of the user's own.
#[derive(Clone, Debug, PartialEq)]
pub struct DotPaint {
    pub circle: FloatRect,
    pub ring: Option<DotRing>,
    pub label_top: i32,
    pub label_bold: bool,
    pub colour: u32,
}

pub fn dot_paint(dot: &DotWell, display_colour: u32, bounds: crate::dialogs::Rect, hover: bool) -> DotPaint {
    let d = 31.0f32;
    let circle = FloatRect { x: bounds.x as f32 + bounds.w as f32 / 2.0 - d / 2.0, y: bounds.y as f32 + 4.5, w: d, h: d };
    let ring = if dot.selected {
        Some(DotRing { expand: 2.5, width: 2.0, accent: true })
    } else if hover {
        Some(DotRing { expand: 2.5, width: 1.0, accent: false })
    } else {
        None
    };
    DotPaint {
        circle,
        ring,
        label_top: bounds.y + (circle.y - bounds.y as f32 + d + 4.0) as i32,
        label_bold: !dot.automatic,
        colour: display_colour,
    }
}

/// What colour a preset cell's frame is painted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRole {
    Accent,
    TextSecondary,
    BorderStrong,
}

/// One preset cell as `PresetGrid::paint` draws it: the thumbnail, its frame (2 px out and 2 px wide
/// for the chosen one, 1 px otherwise) and the name under it (bold when chosen).
#[derive(Clone, Debug, PartialEq)]
pub struct GridCellPaint {
    pub thumb: crate::dialogs::Rect,
    pub frame: crate::dialogs::Rect,
    pub frame_role: FrameRole,
    pub frame_width: i32,
    pub name: crate::dialogs::Rect,
    pub name_bold: bool,
}

pub fn grid_paint(grid: &PresetGrid, width: i32, names: &[String]) -> Vec<GridCellPaint> {
    let mut out = Vec::new();
    for i in 0..grid.items.min(names.len()) {
        let cell = grid.cell_of(i, width);
        let thumb = crate::dialogs::Rect { x: cell.x, y: cell.y, w: cell.w, h: PresetGrid::thumb_height(width) };
        let (expand, frame_role, frame_width) = if i as i32 == grid.chosen {
            (2, FrameRole::Accent, 2)
        } else if i as i32 == grid.hovered {
            (1, FrameRole::TextSecondary, 1)
        } else {
            (1, FrameRole::BorderStrong, 1)
        };
        out.push(GridCellPaint {
            frame: crate::dialogs::Rect { x: thumb.x - expand, y: thumb.y - expand, w: thumb.w + 2 * expand, h: thumb.h + 2 * expand },
            thumb,
            frame_role,
            frame_width,
            name: crate::dialogs::Rect { x: cell.x, y: thumb.y + thumb.h + 3, w: cell.w, h: PresetGrid::NAME_HEIGHT - 3 },
            name_bold: i as i32 == grid.chosen,
        });
    }
    out
}

/// One filled rectangle of the schematic preset thumbnail, with its colour resolved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SchematicRect {
    pub rect: FloatRect,
    pub colour: u32,
}

/// `schematicThumbnail` as data: the layout drawing in the theme's colours (toolbar, browser lines,
/// the channel rack's steps, the playlist's clips, the mixer's strips) at `w` x `h`.
pub fn schematic_rects(spec: &Spec, w: i32, h: i32) -> Vec<SchematicRect> {
    use lynx_platform::theme_palette::{adjusted_palette, mix, workspace_colour};
    let p = adjusted_palette(spec);
    let (fw, fh) = (w as f32, h as f32);
    let mut out: Vec<SchematicRect> = Vec::new();
    let mut push = |x: f32, y: f32, rw: f32, rh: f32, colour: u32| out.push(SchematicRect { rect: FloatRect { x, y, w: rw, h: rh }, colour });
    push(0.0, 0.0, fw, fh, workspace_colour(spec));
    let bar = fh * 0.13;
    push(0.0, 0.0, fw, bar, p.bg3);
    push(fw * 0.30, bar * 0.28, bar * 0.44, bar * 0.44, p.accent);
    for i in 0..6 {
        push(fw * (0.58 + 0.06 * i as f32), bar * 0.3, fw * 0.04, bar * 0.4, p.bg5);
    }
    push(0.0, bar + 1.0, fw * 0.15, fh - bar - 1.0, p.bg2);
    let line_colour = (0.45f32 * 255.0) as u32;
    let line_argb = (line_colour << 24) | (p.text_secondary & 0x00ff_ffff);
    for i in 0..7 {
        push(fw * 0.02, bar + 6.0 + i as f32 * fh * 0.07, fw * (0.07 + 0.01 * (i % 3) as f32), 1.5, line_argb);
    }
    let (rack_x, rack_y, rack_w, rack_h) = (fw * 0.17, bar + fh * 0.05, fw * 0.36, fh * 0.48);
    push(rack_x, rack_y, rack_w, rack_h, p.bg2);
    for row in 0..5 {
        let y = rack_y + 4.0 + row as f32 * rack_h * 0.18;
        push(rack_x + 3.0, y, rack_w * 0.22, rack_h * 0.12, p.bg4);
        for step in 0..8 {
            let lit = (step + row * 3) % 5 == 0;
            let colour = if lit {
                p.accent
            } else if step / 4 % 2 == 0 {
                p.step_off
            } else {
                p.step_off_alt
            };
            push(rack_x + rack_w * (0.3 + 0.085 * step as f32), y, rack_w * 0.065, rack_h * 0.12, colour);
        }
    }
    let (list_x, list_y, list_w, list_h) = (fw * 0.55, bar + fh * 0.05, fw * 0.43, fh * 0.8);
    push(list_x, list_y, list_w, list_h, p.row_white);
    for i in 1..4 {
        push(list_x + list_w * 0.25 * i as f32, list_y, 1.0, list_h, p.grid_bar);
    }
    for row in 0..5 {
        push(
            list_x + list_w * (0.04 + 0.1 * (row % 3) as f32),
            list_y + 4.0 + row as f32 * list_h * 0.19,
            list_w * 0.45,
            list_h * 0.13,
            mix(p.accent, p.row_white, 0.25 + 0.12 * row as f64),
        );
    }
    let (mix_x, mix_y, mix_w, mix_h) = (fw * 0.17, rack_y + rack_h + fh * 0.05, fw * 0.36, fh - (rack_y + rack_h) - fh * 0.09);
    push(mix_x, mix_y, mix_w, mix_h, p.bg2);
    for i in 0..7 {
        let x = mix_x + 3.0 + i as f32 * mix_w * 0.135;
        push(x, mix_y + 3.0, mix_w * 0.1, mix_h - 6.0, p.bg4);
        let level = 0.3 + 0.08 * ((i * 5) % 7) as f32;
        push(x + 1.0, mix_y + mix_h - 3.0 - (mix_h - 6.0) * level, 2.0, (mix_h - 6.0) * level, COLOUR_METER_LOW);
    }
    out
}

/// The thumbnail file beside a user's preset: its name with a .png extension.
pub fn thumbnail_file_for(preset_file: &str) -> String {
    with_extension(preset_file, "png")
}

/// Replaces a path's extension (JUCE's `withFileExtension`): the suffix after the last dot of the
/// file name goes, then `.ext` is added.
pub fn with_extension(path: &str, ext: &str) -> String {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match base.rfind('.') {
        Some(dot) if dot > 0 => format!("{}.{}", &path[..path.len() - base.len() + dot], ext.trim_start_matches('.')),
        _ => format!("{}.{}", path, ext.trim_start_matches('.')),
    }
}

/// The grid's thumbnail cache key: a built-in by name, a user's file by path and modification time.
pub fn thumbnail_cache_key(preset: &ThemePreset, mtime_ms: i64) -> String {
    match &preset.file {
        None => format!("builtin:{}", preset.spec.name),
        Some(f) => format!("{f}:{mtime_ms}"),
    }
}

/// Where a preset cell's picture comes from: the saved PNG when there is a valid one, else the schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbSource {
    Png(String),
    Schematic,
}

pub fn thumbnail_source(preset: &ThemePreset, png_valid: bool) -> ThumbSource {
    match (&preset.file, png_valid) {
        (Some(f), true) => ThumbSource::Png(thumbnail_file_for(f)),
        _ => ThumbSource::Schematic,
    }
}

// --- the theme page's file choosers -------------------------------------------------------------------

/// The `.lynxtheme` extension (ThemeSettings.h).
pub const THEME_FILE_EXTENSION: &str = ".lynxtheme";

/// JUCE's `createLegalFileName`: characters a file name cannot hold become underscores.
pub fn legal_file_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() {
        "_".into()
    } else {
        out
    }
}

/// The file a saved preset goes to: `<user themes>/<legal name>.lynxtheme`.
pub fn preset_file_path(user_themes_folder: &str, name: &str) -> String {
    let file = format!("{}.lynxtheme", legal_file_name(name));
    if user_themes_folder.ends_with(['/', '\\']) {
        format!("{user_themes_folder}{file}")
    } else {
        format!("{user_themes_folder}/{file}")
    }
}

/// The name the save-preset dialog starts with, and what its OK gives back (trimmed, non-empty).
pub fn save_preset_name(spec_name: &str, typed: &str, accepted: bool) -> Option<String> {
    let _ = spec_name;
    if !accepted {
        return None;
    }
    let name = typed.trim();
    (!name.is_empty()).then(|| name.to_string())
}

pub fn save_preset_initial_name(spec_name: &str) -> String {
    if spec_name == "LYNX" {
        "My theme".into()
    } else {
        spec_name.to_string()
    }
}

/// Which chooser the theme page opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChooserKind {
    ImportTheme,
    ExportTheme,
    WorkspaceImage,
    StartupSound,
}

/// A file chooser as the page constructs it: its title, start folder/file and pattern, and the
/// `launchChooser` flags (open/save, can select files, warn about overwriting).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChooserSpec {
    pub title: String,
    pub start: String,
    pub pattern: String,
    pub save_mode: bool,
    pub warn_overwriting: bool,
}

pub fn chooser_spec(kind: ChooserKind, user_themes_folder: &str, backgrounds_folder: &str, music_folder: &str, spec_name: &str) -> ChooserSpec {
    match kind {
        ChooserKind::ImportTheme => ChooserSpec {
            title: "Import theme".into(),
            start: user_themes_folder.into(),
            pattern: format!("*{THEME_FILE_EXTENSION}"),
            save_mode: false,
            warn_overwriting: false,
        },
        ChooserKind::ExportTheme => ChooserSpec {
            title: "Export theme".into(),
            start: preset_file_path(user_themes_folder, spec_name),
            pattern: format!("*{THEME_FILE_EXTENSION}"),
            save_mode: true,
            warn_overwriting: true,
        },
        ChooserKind::WorkspaceImage => ChooserSpec {
            title: "Workspace image".into(),
            start: backgrounds_folder.into(),
            pattern: "*.png;*.jpg;*.jpeg;*.gif".into(),
            save_mode: false,
            warn_overwriting: false,
        },
        ChooserKind::StartupSound => ChooserSpec {
            title: "Startup sound".into(),
            start: music_folder.into(),
            pattern: "*.wav;*.aif;*.aiff;*.flac;*.ogg;*.mp3".into(),
            save_mode: false,
            warn_overwriting: false,
        },
    }
}

/// The theme's workspace image as a file (`imageFile`): empty is no image, an absolute path stays,
/// a relative one lives in the Backgrounds folder.
pub fn image_file(backgrounds_folder: &str, image: &str) -> Option<String> {
    if image.is_empty() {
        return None;
    }
    let path = std::path::Path::new(image);
    if path.is_absolute() {
        Some(image.to_string())
    } else {
        Some(std::path::Path::new(backgrounds_folder).join(path).to_string_lossy().into_owned())
    }
}

/// How a theme stores an image (`imagePathFor`): relative to the Backgrounds folder (with '/') when
/// it is inside it, else its full path.
pub fn image_path_for(backgrounds_folder: &str, file: &str) -> String {
    let folder = std::path::Path::new(backgrounds_folder);
    let path = std::path::Path::new(file);
    match path.strip_prefix(folder) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative.to_string_lossy().replace('\\', "/"),
        _ => file.to_string(),
    }
}

/// What the theme page's files need from the host.
pub trait ThemeFileHost {
    fn is_file(&mut self, path: &str) -> bool;
    /// The parsed `.lynxtheme`, or None when it is not one.
    fn load_theme(&mut self, path: &str) -> Option<Spec>;
    fn image_valid(&mut self, path: &str) -> bool;
    /// The audio file's length in seconds; None when it cannot be read.
    fn audio_seconds(&mut self, path: &str) -> Option<f64>;
    fn backgrounds_has(&mut self, file_name: &str) -> bool;
    fn backgrounds_identical(&mut self, file_name: &str, source: &str) -> bool;
    /// A name in the Backgrounds folder that does not clash (written with a number when it must).
    fn backgrounds_free_name(&mut self, file_name: &str) -> String;
    /// Copies `source` into the Backgrounds folder as `file_name`; the path kept, or None.
    fn backgrounds_copy(&mut self, source: &str, file_name: &str) -> Option<String>;
}

/// What a finished chooser decided.
#[derive(Clone, Debug, PartialEq)]
pub enum ThemeFileOutcome {
    Cancelled,
    /// The imported theme / the chosen image or sound path (a sound is also previewed by the caller).
    Chosen(String),
    Imported(Spec),
    ExportTo(String),
    Message { title: String, text: String },
}

/// Import: nothing chosen (or not a file) cancels; an unparsable file is told off by name.
pub fn import_theme_result(host: &mut impl ThemeFileHost, chosen: Option<&str>) -> ThemeFileOutcome {
    let Some(path) = chosen.filter(|p| !p.is_empty()) else { return ThemeFileOutcome::Cancelled };
    if !host.is_file(path) {
        return ThemeFileOutcome::Cancelled;
    }
    match host.load_theme(path) {
        Some(spec) => ThemeFileOutcome::Imported(spec),
        None => ThemeFileOutcome::Message { title: "Import theme".into(), text: "This file is not a LYNX SHARE theme.".into() },
    }
}

/// Export: the result carries the `.lynxtheme` extension whatever was typed.
pub fn export_theme_result(chosen: Option<&str>) -> ThemeFileOutcome {
    match chosen.filter(|p| !p.is_empty()) {
        Some(path) => ThemeFileOutcome::ExportTo(with_extension(path, THEME_FILE_EXTENSION)),
        None => ThemeFileOutcome::Cancelled,
    }
}

fn file_name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The workspace image: it must exist and read as an image, and it is kept as a copy in the
/// Backgrounds folder (the same file under that name reused, a clashing name numbered).
pub fn workspace_image_result(host: &mut impl ThemeFileHost, backgrounds_folder: &str, chosen: Option<&str>) -> ThemeFileOutcome {
    let Some(path) = chosen.filter(|p| !p.is_empty()) else { return ThemeFileOutcome::Cancelled };
    if !host.is_file(path) {
        return ThemeFileOutcome::Cancelled;
    }
    if !host.image_valid(path) {
        return ThemeFileOutcome::Message {
            title: "Workspace image".into(),
            text: "LYNX SHARE can't read this image (PNG, JPEG or GIF).".into(),
        };
    }
    let in_folder = backgrounds_folder.trim_end_matches(['/', '\\']);
    if path.starts_with(in_folder) && path[in_folder.len()..].starts_with(['/', '\\']) {
        return ThemeFileOutcome::Chosen(path.into());
    }
    let name = file_name_of(path).to_string();
    let name = if host.backgrounds_has(&name) && !host.backgrounds_identical(&name, path) {
        host.backgrounds_free_name(&name)
    } else {
        name
    };
    match host.backgrounds_copy(path, &name) {
        Some(kept) => ThemeFileOutcome::Chosen(kept),
        None => ThemeFileOutcome::Chosen(path.into()),
    }
}

/// The startup sound: readable, and at most 30 seconds (it plays in full at every start).
pub fn startup_sound_result(host: &mut impl ThemeFileHost, chosen: Option<&str>) -> ThemeFileOutcome {
    let Some(path) = chosen.filter(|p| !p.is_empty()) else { return ThemeFileOutcome::Cancelled };
    if !host.is_file(path) {
        return ThemeFileOutcome::Cancelled;
    }
    match host.audio_seconds(path) {
        None => ThemeFileOutcome::Message { title: "Startup sound".into(), text: "LYNX SHARE can't read this audio file.".into() },
        Some(seconds) if seconds > 30.0 => ThemeFileOutcome::Message {
            title: "Startup sound".into(),
            text: "Choose a sound of 30 seconds or less: it plays in full every time LYNX SHARE starts.".into(),
        },
        Some(_) => ThemeFileOutcome::Chosen(path.into()),
    }
}

/// Gap before the first LYNX-own tab (`SettingsTab::groupGap` in `ui/SettingsDialog.cpp`).
pub const TAB_GROUP_GAP: i32 = 12;

/// Best tab width for `SettingsTab::getBestTabLength`.
pub fn tab_length(text_width: f32, gap_before: bool) -> i32 {
    text_width.round() as i32 + 26 + if gap_before { TAB_GROUP_GAP } else { 0 }
}

/// The background a tab paints: the front tab's raised one, or the hover/press one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBg {
    Front,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabTextRole {
    Primary,
    PrimaryFaded,
    Secondary,
}

/// `SettingsTab::paintButton` as data: the area after the group gap, its background and accent
/// underline (front tab), and the text's role, alpha (dimmed by a search with no match) and bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabPaint {
    pub area: crate::dialogs::Rect,
    pub bg: Option<(crate::dialogs::Rect, TabBg)>,
    pub underline: Option<crate::dialogs::Rect>,
    pub text_role: TabTextRole,
    pub text_alpha: f32,
    pub text_bounds: crate::dialogs::Rect,
}

pub fn tab_paint(active: crate::dialogs::Rect, gap: i32, front: bool, over: bool, down: bool, matches: i32) -> TabPaint {
    use crate::dialogs::Rect;
    let area = Rect { x: active.x + gap, y: active.y, w: active.w - gap, h: active.h };
    let bg = (front || over || down).then(|| {
        (Rect { x: area.x + 2, y: area.y + 3, w: area.w - 4, h: area.h - 6 }, if front { TabBg::Front } else { TabBg::Other })
    });
    let underline = front.then(|| Rect { x: area.x + 10, y: area.y + area.h - 2, w: area.w - 20, h: 2 });
    let (text_role, base_alpha) = if front {
        (TabTextRole::Primary, 1.0)
    } else if over {
        (TabTextRole::PrimaryFaded, 0.85)
    } else {
        (TabTextRole::Secondary, 1.0)
    };
    TabPaint {
        area,
        bg,
        underline,
        text_role,
        text_alpha: base_alpha * if matches == 0 { 0.35 } else { 1.0 },
        text_bounds: Rect { x: area.x + 4, y: area.y, w: area.w - 8, h: area.h },
    }
}

/// Whether `x` hits the tab itself rather than its leading group gap (`SettingsTab::hitTest`).
pub fn tab_hit_test(x: i32, gap_before: bool) -> bool {
    x >= if gap_before { TAB_GROUP_GAP } else { 0 }
}

/// Dimming multiplier for a tab's label while Settings' find bar has an active query (`SettingsTab::paintButton`).
/// `-1` means no search is active; `0` means no matches on this tab.
pub fn tab_text_alpha_multiplier(matches: i32) -> f32 {
    if matches == 0 { 0.35 } else { 1.0 }
}

/// Minimum height of `InfoPage` (`14 + 36 + 4 * 36 + 22 + 84 + 8 + 26 + 2 + 26 + 14`).
pub const INFO_PAGE_MINIMUM_HEIGHT: i32 = 376;

/// Genre suggestions offered by `InfoPage::showGenres`.
pub const COMMON_GENRES: &[&str] = &[
    "Ambient", "Bass house", "Blues", "Classical", "Country", "Dance", "Deep house", "Disco",
    "Drum & bass", "Dubstep", "EDM", "Electro", "Electronic", "Funk", "Future bass", "Funk carioca",
    "Hardstyle", "Hip-hop", "House", "Jazz", "Lo-fi", "Metal", "Phonk", "Pop", "R&B", "Reggae",
    "Reggaeton", "Rock", "Soul", "Synthwave", "Techno", "Trance", "Trap",
];

/// Typed fields of `InfoPage::typed()`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectInfoFields {
    pub title: String,
    pub author: String,
    pub genre: String,
    pub url: String,
    pub comments: String,
    pub show_on_open: bool,
}

impl ProjectInfoFields {
    /// Normalizes typed metadata the same way `InfoPage::typed()` does before committing.
    pub fn normalized(&self) -> Self {
        Self {
            title: self.title.trim().to_string(),
            author: self.author.trim().to_string(),
            genre: self.genre.trim().to_string(),
            url: self.url.trim().to_string(),
            comments: self.comments.trim_end().replace("\r\n", "\n"),
            show_on_open: self.show_on_open,
        }
    }
}

/// Formats `InfoPage::timerCallback`'s created/working-time line.
pub fn format_working_time(created_text: Option<&str>, work_seconds: i64) -> String {
    let created = created_text.filter(|s| !s.is_empty()).unwrap_or("\u{2014}");
    let work = work_seconds.max(0);
    format!(
        "Created: {created}    Working time: {}:{:02}:{:02}",
        work / 3600,
        (work / 60) % 60,
        work % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::settings::SettingsPage;

    #[test]
    fn tabs_are_fl_order_then_lynx_own() {
        assert_eq!(TAB_ORDER.len(), 9);
        assert_eq!(FIRST_OWN_TAB, 7);
        assert_eq!(page_at(0), Some(SettingsPage::Midi));
        assert_eq!(page_at(7), Some(SettingsPage::Link));
        assert_eq!(page_at(8), Some(SettingsPage::Extras));
        assert_eq!(page_at(-1), None);
        assert_eq!(page_at(9), None);
        assert_eq!(current_page(99), SettingsPage::Audio);
        for p in TAB_ORDER {
            assert_eq!(page_at(index_of(p)), Some(p));
        }
    }

    #[test]
    fn the_reset_bar_asks_then_offers_undo() {
        let mut bar = ResetBarModel::new(SettingsPage::Audio, true, "The device stays.");
        assert_eq!(bar.primary_button(), Some(ResetButton::Reset));
        assert_eq!(bar.line_text(), None);
        bar.begin_confirm();
        assert_eq!(bar.state, ResetState::Confirm);
        assert_eq!(bar.primary_button(), Some(ResetButton::Confirm));
        assert_eq!(bar.secondary_button(), Some(ResetButton::Cancel));
        assert_eq!(bar.line_text().as_deref(), Some("Reset the Audio page to its defaults?"));
        assert_eq!(bar.line_tooltip(), "The device stays.");
        // cancel goes back
        bar.cancel();
        assert_eq!(bar.state, ResetState::Idle);
        // a reset that did nothing goes back to the button
        bar.begin_confirm();
        bar.confirm(false);
        assert_eq!(bar.state, ResetState::Idle);
        // one that did something offers Undo, until its 12 s end
        bar.begin_confirm();
        bar.confirm(true);
        assert_eq!(bar.state, ResetState::Done);
        assert_eq!(bar.primary_button(), Some(ResetButton::Undo));
        assert_eq!(bar.line_text().as_deref(), Some("Audio: back at the defaults."));
        bar.timeout();
        assert_eq!(bar.state, ResetState::Idle);
        // a page change ends the offer too
        bar.begin_confirm();
        bar.confirm(true);
        bar.page_changed(SettingsPage::Midi, false, "Devices stay.");
        assert_eq!(bar.state, ResetState::Idle);
        assert_eq!(bar.page, SettingsPage::Midi);
        assert!(!bar.can_reset);
        assert!(bar.reset_tooltip().starts_with("Nothing on this page to reset."));
    }

    #[test]
    fn a_page_that_cannot_reset_never_asks() {
        let mut bar = ResetBarModel::new(SettingsPage::Project, false, "Undo edits it.");
        bar.begin_confirm();
        assert_eq!(bar.state, ResetState::Idle);
    }

    #[test]
    fn the_bar_widens_while_it_asks() {
        let mut bar = ResetBarModel::new(SettingsPage::Audio, true, "");
        assert_eq!(bar.width(600), 150);
        bar.begin_confirm();
        assert_eq!(bar.width(600), 340);
        assert_eq!(bar.width(1000), 470);
        bar.confirm(true);
        assert_eq!(bar.width(600), 340);
    }

    // SettingsDialog.cpp ResetBar::resized
    #[test]
    fn the_reset_bar_places_its_buttons_for_each_state() {
        use crate::dialogs::Rect;
        let widths = [80, 50, 60, 45]; // the text: each button is 22 wider
        let idle = reset_bar_layout(400, 30, ResetState::Idle, widths);
        assert_eq!(idle.reset, Some(Rect { x: 298, y: 6, w: 102, h: 19 }));
        assert_eq!((idle.confirm, idle.cancel, idle.undo, idle.line), (None, None, None, None));
        let ask = reset_bar_layout(400, 30, ResetState::Confirm, widths);
        assert_eq!(ask.cancel, Some(Rect { x: 318, y: 6, w: 82, h: 19 }));
        assert_eq!(ask.confirm, Some(Rect { x: 240, y: 6, w: 72, h: 19 }));
        assert_eq!(ask.line, Some(Rect { x: 0, y: 6, w: 232, h: 19 }));
        let done = reset_bar_layout(400, 30, ResetState::Done, widths);
        assert_eq!(done.undo, Some(Rect { x: 333, y: 6, w: 67, h: 19 }));
        assert_eq!(done.line, Some(Rect { x: 0, y: 6, w: 325, h: 19 }));
        // never wider than the bar
        assert_eq!(reset_bar_layout(50, 30, ResetState::Idle, widths).reset, Some(Rect { x: 0, y: 6, w: 50, h: 19 }));
    }

    #[derive(Default)]
    struct Host {
        reset: Vec<SettingsPage>,
        undone: Vec<SettingsPage>,
        ok: bool,
    }

    impl SettingsHost for Host {
        fn reset_general(&mut self) -> bool { self.reset.push(SettingsPage::General); self.ok }
        fn reset_audio(&mut self) -> bool { self.reset.push(SettingsPage::Audio); self.ok }
        fn reset_midi(&mut self) -> bool { self.reset.push(SettingsPage::Midi); self.ok }
        fn reset_theme(&mut self) -> bool { self.reset.push(SettingsPage::Theme); self.ok }
        fn reset_link(&mut self) -> bool { self.reset.push(SettingsPage::Link); self.ok }
        fn reset_extras(&mut self) -> bool { self.reset.push(SettingsPage::Extras); self.ok }
        fn undo_reset(&mut self, page: SettingsPage) { self.undone.push(page); }
    }

    #[test]
    fn reset_and_undo_go_through_the_host() {
        let mut host = Host { ok: true, ..Default::default() };
        let mut bar = ResetBarModel::new(SettingsPage::Midi, true, "");
        let mut undo_page = None;
        bar.begin_confirm();
        confirm_reset(&mut bar, &mut host, &mut undo_page);
        assert_eq!(host.reset, [SettingsPage::Midi]);
        assert_eq!(bar.state, ResetState::Done);
        assert_eq!(undo_page, Some(SettingsPage::Midi));
        undo_reset(&mut bar, &mut host, &mut undo_page);
        assert_eq!(host.undone, [SettingsPage::Midi]);
        assert_eq!(bar.state, ResetState::Idle);
        assert_eq!(undo_page, None);
        // no reset on Files / Project / Info
        for page in [SettingsPage::Files, SettingsPage::Project, SettingsPage::Info] {
            let mut h = Host { ok: true, ..Default::default() };
            assert!(!reset_page(&mut h, page));
            assert!(h.reset.is_empty());
        }
        // a reset that did nothing is not offered for undo
        let mut host = Host { ok: false, ..Default::default() };
        let mut bar = ResetBarModel::new(SettingsPage::Audio, true, "");
        let mut undo_page = None;
        bar.begin_confirm();
        confirm_reset(&mut bar, &mut host, &mut undo_page);
        assert_eq!(bar.state, ResetState::Idle);
        assert_eq!(undo_page, None);
    }

    #[test]
    fn a_built_in_preset_keeps_the_image_and_look_settings() {
        let mut old = Spec::default();
        old.image = "bg.png".into();
        old.fit = lynx_platform::theme_palette::ImageFit::Stretch;
        old.image_opacity = 0.5;
        old.dim = 0.25;
        old.startup_sound = "chime.wav".into();
        old.grid_intensity = 1.4;
        old.soft = true;
        old.menu_style = lynx_platform::theme_palette::MenuStyle::FlClassic;
        old.hue = 0.5;
        old.dots[0] = 0xff00ff00;
        let mut page = ThemePageModel::new(old);
        let mut preset = Spec { accent: 0xff112233, background: 0xff445566, ..Spec::default() };
        preset.menu_style = lynx_platform::theme_palette::MenuStyle::LynxDark;
        preset.soft = false;
        preset.grid_intensity = 1.0;
        preset.image = "other.png".into();
        let chosen = ThemePreset { spec: preset, file: None };
        assert!(page.choose_preset(&chosen, None));
        assert_eq!(page.spec.accent, 0xff112233);
        assert_eq!(page.spec.background, 0xff445566);
        // kept
        assert_eq!(page.spec.image, "bg.png");
        assert_eq!(page.spec.image_opacity, 0.5);
        assert_eq!(page.spec.dim, 0.25);
        assert_eq!(page.spec.startup_sound, "chime.wav");
        assert_eq!(page.spec.grid_intensity, 1.4);
        assert!(page.spec.soft);
        assert_eq!(page.spec.menu_style, lynx_platform::theme_palette::MenuStyle::FlClassic);
        // cleared: the adjustments and the dots
        assert!(!page.spec.has_adjustments() && !page.spec.has_dots());
        assert!(page.save_pending);
        // a user's preset replaces everything
        let user = Spec { name: "mine".into(), accent: 0xff010203, ..Spec::default() };
        let chosen = ThemePreset { spec: Spec::default(), file: Some("/t/x.lynxtheme".into()) };
        assert!(page.choose_preset(&chosen, Some(user.clone())));
        assert_eq!(page.spec, user);
        // an unreadable user preset changes nothing
        let before = page.spec.clone();
        assert!(!page.choose_preset(&chosen, None));
        assert_eq!(page.spec, before);
    }

    #[test]
    fn editing_applies_live_and_saves_on_the_timer() {
        let mut page = ThemePageModel::new(Spec::default());
        assert!(!page.flush());
        page.edit(|s| s.accent = 0xffabcdef);
        assert_eq!(page.spec.accent, 0xffabcdef);
        assert!(page.save_pending);
        assert!(page.flush());
        assert!(!page.save_pending && !page.flush());
        page.reset();
        assert_eq!(page.spec, Spec::default());
        assert!(page.save_pending);
    }

    // ThemeSettings.cpp ThemePage::switchSlot
    #[test]
    fn the_ab_slots_keep_two_versions_of_the_theme() {
        let mut page = ThemePageModel::new(Spec::default());
        assert_eq!(page.active_slot, 0);
        assert_eq!(page.slots, [Spec::default(), Spec::default()]);
        assert!(!page.switch_slot(0)); // already lit
        assert!(!page.switch_slot(2)); // no such slot
        page.edit(|s| s.accent = 0xff112233);
        // B is still the theme from when the page opened
        assert!(page.switch_slot(1));
        assert_eq!(page.active_slot, 1);
        assert_eq!(page.slots[0].accent, 0xff112233);
        assert_eq!(page.spec, Spec::default());
        assert!(page.save_pending);
        // an edit of B, then back to A: each version keeps its state
        page.edit(|s| s.background = 0xff445566);
        assert!(page.switch_slot(0));
        assert_eq!(page.spec.accent, 0xff112233);
        assert_eq!(page.spec.background, Spec::default().background);
        assert!(page.switch_slot(1));
        assert_eq!(page.spec.background, 0xff445566);
    }

    // ThemeSettings.cpp ThemePage::editSoon (and Soon::timerCallback)
    #[test]
    fn a_knobs_change_waits_for_its_short_timer_before_the_save() {
        let mut page = ThemePageModel::new(Spec::default());
        assert!(!page.soon_fired());
        page.edit_soon(|s| s.hue = 12.0);
        assert_eq!(page.spec.hue, 12.0);
        assert!(page.soon_pending);
        assert!(!page.save_pending); // the save timer has not started yet
        assert!(page.soon_fired());
        assert!(!page.soon_pending && page.save_pending);
        assert!(!page.soon_fired());
        assert!(page.flush());
    }

    #[test]
    fn the_ringed_preset_is_the_matching_one_else_the_default_look() {
        let a = Spec { accent: 0xff111111, ..Spec::default() };
        let b = Spec { accent: 0xff222222, ..Spec::default() };
        let presets = vec![
            ThemePreset { spec: a.clone(), file: None },
            ThemePreset { spec: b.clone(), file: None },
        ];
        let mut page = ThemePageModel::new(a.clone());
        assert_eq!(page.matching_preset(&presets), 0);
        page.chosen = -1;
        assert_eq!(page.choose_default_look(&presets), 0);
        page.spec = b.clone();
        assert_eq!(page.choose_default_look(&presets), 1);
        // an adjustment means it is not a stock look
        page.spec.hue = 12.0;
        assert_eq!(page.choose_default_look(&presets), -1);
        // a chosen preset stays chosen
        page.chosen = 1;
        assert_eq!(page.choose_default_look(&presets), 1);
    }

    // ThemeSettings.cpp ThemePage::refresh (the ringed preset)
    #[test]
    fn a_users_exact_preset_rings_over_a_built_in_look_alike() {
        let look = Spec { accent: 0xff112233, background: 0xff445566, ..Spec::default() };
        let builtin = ThemePreset { spec: look.clone(), file: None };
        let user = ThemePreset { spec: look.clone(), file: Some("/t/mine.lynxtheme".into()) };
        let page = ThemePageModel::new(look.clone());
        assert_eq!(page.matching_preset(&[builtin.clone()]), 0);
        assert_eq!(page.matching_preset(&[builtin.clone(), user]), 1);
        // a change of the adjustments drops the built-in match; an exact user preset still rings
        let mut adjusted = page;
        adjusted.spec.hue = 12.0;
        assert_eq!(adjusted.matching_preset(&[builtin]), -1);
        let exact = ThemePreset { spec: adjusted.spec.clone(), file: Some("/t/exact.lynxtheme".into()) };
        assert_eq!(adjusted.matching_preset(&[exact]), 0);
    }

    #[test]
    fn the_panel_shows_switches_and_rebuilds_pages() {
        let mut panel = SettingsPanelModel::new();
        assert_eq!(panel.pages, TAB_ORDER);
        assert_eq!(panel.current_page(), SettingsPage::Midi);
        assert!(panel.show_page(SettingsPage::Theme));
        assert_eq!(panel.current_tab, index_of(SettingsPage::Theme));
        assert_eq!(panel.current_page(), SettingsPage::Theme);
        // the bottom row: reset takes its width, find the rest
        let mut reset = ResetBarModel::new(SettingsPage::Theme, true, "");
        assert_eq!(panel.resized(600, &reset), (150, 450));
        assert_eq!(panel.find_right_inset, 150);
        reset.begin_confirm();
        assert_eq!(panel.resized(600, &reset), (340, 260));
        // a reset rebuilds the page where it is, clearing a find that points into it
        let plan = panel.rebuild(SettingsPage::Theme, true);
        assert_eq!(plan.page, SettingsPage::Theme);
        assert_eq!(plan.tab, panel.current_tab);
        assert!(plan.clear_find && plan.replace_tab && plan.resize_tabs);
        assert_eq!(plan.keep_current, panel.current_tab);
        let plan = panel.rebuild(SettingsPage::Theme, false);
        assert!(!plan.clear_find);
        // a tab change puts the bar back at its button
        reset.confirm(true);
        assert_eq!(reset.state, ResetState::Done);
        panel.tab_changed(&mut reset, true, "");
        assert_eq!(reset.state, ResetState::Idle);
    }

    #[test]
    fn the_theme_page_wells_and_dots_select_one_at_a_time() {
        let mut spec = Spec::default();
        spec.dots[0] = 0xff112233;
        let mut page = ThemePageData::new(&spec, 4);
        assert_eq!(page.wells.len(), 3);
        assert_eq!(page.dots.len(), DOT_COUNT);
        assert!(page.dots[0].selected == false && !page.dots[0].automatic);
        assert!(page.dots[1].automatic);
        // a well clears the dot; a dot clears the wells
        page.select_well(WellId::Background);
        assert_eq!(page.selected_well, Some(WellId::Background));
        assert_eq!(page.selected_dot, None);
        assert!(page.wells[1].selected && !page.wells[0].selected);
        page.select_dot(2);
        assert_eq!(page.selected_dot, Some(2));
        assert_eq!(page.selected_well, None);
        assert!(page.wells.iter().all(|w| !w.selected));
        assert!(page.dots[2].selected && !page.dots[0].selected);
        // out of range does nothing
        page.select_dot(99);
        assert_eq!(page.selected_dot, Some(2));
        // a dot back to automatic
        page.set_dot_colour(0, None);
        assert!(page.dots[0].automatic && page.dots[0].colour == 0);
        page.set_dot_colour(0, Some(0xff445566));
        assert!(!page.dots[0].automatic);
        // a well's note is its hex (workspace: "auto" at 0)
        page.set_well_colour(WellId::Accent, 0xff010203);
        assert_eq!(page.wells[0].note, "#010203");
        page.set_well_colour(WellId::Workspace, 0);
        assert_eq!(page.wells[2].note, "auto");
        // back into a spec
        page.set_well_colour(WellId::Accent, 0xffaabbcc);
        let applied = page.apply_to(&spec);
        assert_eq!(applied.accent, 0xffaabbcc);
        assert_eq!(applied.dots[0], 0xff445566);
        assert_eq!(applied.workspace, 0);
    }

    #[test]
    fn the_preset_grid_hits_its_cells() {
        let grid = PresetGrid { items: 5, ..Default::default() };
        let width = 600;
        assert_eq!(PresetGrid::thumb_width(width), 190);
        assert_eq!(PresetGrid::thumb_height(width), 107);
        assert_eq!(grid.cell_of(0, width), crate::dialogs::Rect { x: 2, y: 2, w: 190, h: 127 });
        assert_eq!(grid.cell_of(1, width), crate::dialogs::Rect { x: 204, y: 2, w: 190, h: 127 });
        assert_eq!(grid.cell_of(3, width), crate::dialogs::Rect { x: 2, y: 141, w: 190, h: 127 });
        // two rows: 2 * (107 + 20 + 12)
        assert_eq!(grid.height_for(width), 278);
        assert_eq!(PresetGrid { items: 0, ..Default::default() }.height_for(width), 0);
        // hit testing: inside, on the edge (exclusive), in the gap, outside, past the last item
        assert_eq!(grid.index_at(10, 10, width), 0);
        assert_eq!(grid.index_at(203, 10, width), -1); // the gap
        assert_eq!(grid.index_at(204, 10, width), 1);
        assert_eq!(grid.index_at(0, 0, width), -1);
        assert_eq!(grid.index_at(2 + 190, 2, width), -1); // right edge is exclusive
        assert_eq!(grid.index_at(10, 200, width), 3); // the second row's cell 3 is at y 141..268
        let mut grid = PresetGrid { items: 5, ..Default::default() };
        assert!(grid.hover(10, 10, width));
        assert_eq!(grid.hovered, 0);
        assert!(!grid.hover(20, 10, width)); // same cell
        assert!(grid.hover(-1, -1, width));
        assert_eq!(grid.hovered, -1);
        assert_eq!(grid.pick(10, 10, width), Some(0));
        assert_eq!(grid.chosen, 0);
        assert_eq!(grid.pick(-1, -1, width), None);
        assert_eq!(grid.chosen, 0);
    }

    #[test]
    fn the_wells_and_dots_paint_as_data() {
        let mut spec = Spec::default();
        spec.dots[3] = 0;
        let palette = lynx_platform::theme_palette::adjusted_palette(&spec);
        // a user's own dot colour wins (alpha forced); automatic ones come from the theme
        spec.dots[0] = 0x00112233;
        assert_eq!(dot_well_colour(&spec, &palette, 0), 0xff112233);
        assert_eq!(dot_well_colour(&spec, &palette, 1), palette.accent_hover);
        assert_eq!(dot_well_colour(&spec, &palette, 3), COLOUR_INFO);
        assert_eq!(dot_well_colour(&spec, &palette, 5), COLOUR_METER_LOW);
        assert_eq!(dot_well_colour(&spec, &palette, 6), COLOUR_AUDIO_CLIP);
        assert_eq!(dot_well_colour(&spec, &palette, 7), palette.text_primary);
        assert_eq!(dot_well_colour(&spec, &palette, 8), lynx_platform::theme_palette::default_track_colour(&spec));
        // well painting: bg by state, square swatch, label top half, note below
        let page = ThemePageData::new(&spec, 0);
        let bounds = crate::dialogs::Rect { x: 10, y: 20, w: 200, h: 40 };
        let paint = well_paint(&page.wells[0], bounds, false);
        assert_eq!(paint.bg, WellBg::Normal);
        assert!(!paint.accent_frame);
        assert_eq!(paint.swatch, crate::dialogs::Rect { x: 18, y: 26, w: 28, h: 28 });
        assert_eq!(paint.label.y, 26);
        assert_eq!(paint.note.y, 26 + 14);
        assert_eq!(paint.note_text, page.wells[0].note);
        let hover = well_paint(&page.wells[0], bounds, true);
        assert_eq!(hover.bg, WellBg::Hover);
        let mut page2 = ThemePageData::new(&spec, 0);
        page2.select_well(WellId::Accent);
        assert_eq!(well_paint(&page2.wells[0], bounds, false).bg, WellBg::Selected);
        assert!(well_paint(&page2.wells[0], bounds, false).accent_frame);
        // a well with no note shows its hex
        let mut bare = page.wells[0].clone();
        bare.note = String::new();
        bare.colour = 0xff010203;
        assert_eq!(well_paint(&bare, bounds, false).note_text, "#010203");
        // dot painting: Ø31 at y+4.5, ring only when selected/hovered, bold for the user's own
        let dot_bounds = crate::dialogs::Rect { x: 0, y: 0, w: 80, h: 60 };
        let own = dot_paint(&page.dots[0], 0xff112233, dot_bounds, false);
        assert_eq!(own.circle, FloatRect { x: 40.0 - 15.5, y: 4.5, w: 31.0, h: 31.0 });
        assert_eq!(own.label_top, 39);
        assert!(own.label_bold);
        assert_eq!(own.ring, None);
        let auto = dot_paint(&page.dots[1], palette.accent_hover, dot_bounds, true);
        assert!(!auto.label_bold);
        assert_eq!(auto.ring, Some(DotRing { expand: 2.5, width: 1.0, accent: false }));
        let mut page3 = ThemePageData::new(&spec, 0);
        page3.select_dot(1);
        let chosen = dot_paint(&page3.dots[1], palette.accent_hover, dot_bounds, false);
        assert_eq!(chosen.ring, Some(DotRing { expand: 2.5, width: 2.0, accent: true }));
    }

    // ThemeSettings.cpp applyDrawingDots
    #[test]
    fn the_drawing_dots_resolve_to_theme_colours() {
        use lynx_platform::theme_palette::Dot;
        let palette = lynx_platform::theme_palette::default_palette();
        let mut spec = Spec::default();
        let builtin = drawing_colours(&spec, &palette);
        assert_eq!(builtin.info, COLOUR_INFO);
        assert_eq!(builtin.meter_low, COLOUR_METER_LOW);
        assert_eq!(builtin.audio_clip, COLOUR_AUDIO_CLIP);
        assert_eq!(builtin.step_on, palette.accent);
        assert_eq!(builtin.selection, palette.accent);
        assert_eq!(builtin.default_track, lynx_platform::theme_palette::default_track_colour(&spec));
        assert!(!builtin.meter_zones_own);
        assert_eq!((builtin.meter_yellow_db, builtin.meter_red_db), (-6.0, 0.0));

        // a dot of the user's wins, its alpha forced; the others keep their built-in colour
        spec.dots[Dot::Option as usize] = 0x00123456;
        spec.dots[Dot::Steps as usize] = 0x00abcdef;
        let own = drawing_colours(&spec, &palette);
        assert_eq!(own.info, 0xff123456);
        assert_eq!(own.step_on, 0xffabcdef);
        assert_eq!(own.meter_low, COLOUR_METER_LOW);

        // the meter thresholds: red is never under 1 dB over yellow
        spec.meter_zones = true;
        spec.meter_yellow_db = -6.0;
        spec.meter_red_db = -9.0;
        let meters = drawing_colours(&spec, &palette);
        assert!(meters.meter_zones_own);
        assert_eq!((meters.meter_yellow_db, meters.meter_red_db), (-6.0, -5.0));
        spec.meter_red_db = -2.0;
        assert_eq!(drawing_colours(&spec, &palette).meter_red_db, -2.0);
    }

    #[test]
    fn the_grid_paint_and_the_schematic_thumbnail() {
        let mut grid = PresetGrid { items: 3, chosen: 1, hovered: 2 };
        let names = vec!["A".into(), "B".into(), "C".into()];
        let cells = grid_paint(&grid, 600, &names);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0].thumb, crate::dialogs::Rect { x: 2, y: 2, w: 190, h: 107 });
        assert_eq!(cells[0].frame_role, FrameRole::BorderStrong);
        assert_eq!(cells[1].frame, crate::dialogs::Rect { x: 204 - 2, y: 0, w: 194, h: 111 });
        assert_eq!(cells[1].frame_role, FrameRole::Accent);
        assert_eq!(cells[1].frame_width, 2);
        assert!(cells[1].name_bold);
        assert_eq!(cells[1].name, crate::dialogs::Rect { x: 204, y: 2 + 107 + 3, w: 190, h: 17 });
        assert_eq!(cells[2].frame_role, FrameRole::TextSecondary);
        grid.hovered = -1;
        assert_eq!(grid_paint(&grid, 600, &names)[2].frame_role, FrameRole::BorderStrong);
        // the schematic: background, toolbar, rack steps, playlist clips, mixer levels
        let spec = Spec::default();
        let rects = schematic_rects(&spec, 184, 104);
        let palette = lynx_platform::theme_palette::adjusted_palette(&spec);
        assert_eq!(rects[0].colour, lynx_platform::theme_palette::workspace_colour(&spec));
        assert_eq!(rects[1].colour, palette.bg3);
        assert!((rects[1].rect.h - 104.0 * 0.13).abs() < 0.01);
        assert!(rects.iter().any(|r| r.colour == palette.accent)); // transport + lit steps + clips
        assert!(rects.iter().any(|r| r.colour == COLOUR_METER_LOW)); // mixer levels
        assert!(rects.iter().any(|r| r.rect.w == 1.0 && r.colour == palette.grid_bar)); // playlist bars
        // thumbnail source and cache keys
        let user = ThemePreset { spec: spec.clone(), file: Some("/t/mine.lynxtheme".into()) };
        assert_eq!(thumbnail_file_for("/t/mine.lynxtheme"), "/t/mine.png");
        assert_eq!(thumbnail_source(&user, true), ThumbSource::Png("/t/mine.png".into()));
        assert_eq!(thumbnail_source(&user, false), ThumbSource::Schematic);
        let builtin = ThemePreset { spec: spec.clone(), file: None };
        assert_eq!(thumbnail_source(&builtin, true), ThumbSource::Schematic);
        assert_eq!(thumbnail_cache_key(&builtin, 5), "builtin:LYNX");
        assert_eq!(thumbnail_cache_key(&user, 5), "/t/mine.lynxtheme:5");
    }

    // ThemeSettings.cpp imageFile / imagePathFor
    #[test]
    fn a_workspace_image_is_stored_relative_to_its_folder() {
        assert_eq!(image_file("/bg", ""), None);
        assert_eq!(image_file("/bg", "/pics/wall.png"), Some("/pics/wall.png".into()));
        assert_eq!(image_file("/bg", "wall.png"), Some("/bg/wall.png".into()));
        assert_eq!(image_file("/bg/", "sub/wall.png"), Some("/bg/sub/wall.png".into()));
        // inside the folder: relative, with '/'
        assert_eq!(image_path_for("/bg", "/bg/wall.png"), "wall.png");
        assert_eq!(image_path_for("/bg", "/bg/sub/wall.png"), "sub/wall.png");
        // outside, a sibling with the same prefix, or the folder itself: the full path
        assert_eq!(image_path_for("/bg", "/pics/wall.png"), "/pics/wall.png");
        assert_eq!(image_path_for("/bg", "/bg2/wall.png"), "/bg2/wall.png");
        assert_eq!(image_path_for("/bg", "/bg"), "/bg");
    }

    #[test]
    fn the_theme_file_choosers_decide_as_the_cpp() {
        struct Fake {
            files: Vec<String>,
            spec: Option<Spec>,
            seconds: Option<f64>,
            valid_image: bool,
            has: bool,
            identical: bool,
        }
        impl ThemeFileHost for Fake {
            fn is_file(&mut self, path: &str) -> bool {
                self.files.iter().any(|f| f == path)
            }
            fn load_theme(&mut self, _path: &str) -> Option<Spec> {
                self.spec.clone()
            }
            fn image_valid(&mut self, _path: &str) -> bool {
                self.valid_image
            }
            fn audio_seconds(&mut self, _path: &str) -> Option<f64> {
                self.seconds
            }
            fn backgrounds_has(&mut self, _name: &str) -> bool {
                self.has
            }
            fn backgrounds_identical(&mut self, _name: &str, _source: &str) -> bool {
                self.identical
            }
            fn backgrounds_free_name(&mut self, name: &str) -> String {
                format!("bg-{name}")
            }
            fn backgrounds_copy(&mut self, _source: &str, name: &str) -> Option<String> {
                Some(format!("/bg/{name}"))
            }
        }
        let mut host = Fake { files: vec!["/t/a.lynxtheme".into()], spec: Some(Spec::default()), seconds: Some(2.0), valid_image: true, has: false, identical: false };
        // chooser specs
        assert_eq!(chooser_spec(ChooserKind::ImportTheme, "/ut", "/bg", "/music", "LYNX").pattern, "*.lynxtheme");
        let export = chooser_spec(ChooserKind::ExportTheme, "/ut", "/bg", "/music", "My: Theme?");
        assert!(export.save_mode && export.warn_overwriting);
        assert_eq!(export.start, "/ut/My_ Theme_.lynxtheme");
        assert_eq!(chooser_spec(ChooserKind::WorkspaceImage, "/ut", "/bg", "/music", "LYNX").pattern, "*.png;*.jpg;*.jpeg;*.gif");
        assert_eq!(chooser_spec(ChooserKind::StartupSound, "/ut", "/bg", "/music", "LYNX").start, "/music");
        // import
        assert_eq!(import_theme_result(&mut host, None), ThemeFileOutcome::Cancelled);
        assert_eq!(import_theme_result(&mut host, Some("/nope")), ThemeFileOutcome::Cancelled);
        assert!(matches!(import_theme_result(&mut host, Some("/t/a.lynxtheme")), ThemeFileOutcome::Imported(_)));
        host.spec = None;
        assert!(matches!(import_theme_result(&mut host, Some("/t/a.lynxtheme")), ThemeFileOutcome::Message { .. }));
        // export gains the extension
        assert_eq!(export_theme_result(Some("/ut/x")), ThemeFileOutcome::ExportTo("/ut/x.lynxtheme".into()));
        assert_eq!(export_theme_result(Some("/ut/x.foo")), ThemeFileOutcome::ExportTo("/ut/x.lynxtheme".into()));
        assert_eq!(export_theme_result(None), ThemeFileOutcome::Cancelled);
        // workspace image: kept copy, numbered on a clash, invalid told off, already-in-folder kept
        host.files.push("/pics/wall.png".into());
        host.files.push("/bg/already.png".into());
        assert_eq!(workspace_image_result(&mut host, "/bg", Some("/pics/wall.png")), ThemeFileOutcome::Chosen("/bg/wall.png".into()));
        host.has = true;
        assert_eq!(workspace_image_result(&mut host, "/bg", Some("/pics/wall.png")), ThemeFileOutcome::Chosen("/bg/bg-wall.png".into()));
        host.has = false;
        assert_eq!(workspace_image_result(&mut host, "/bg", Some("/bg/already.png")), ThemeFileOutcome::Chosen("/bg/already.png".into()));
        host.valid_image = false;
        assert!(matches!(workspace_image_result(&mut host, "/bg", Some("/pics/wall.png")), ThemeFileOutcome::Message { .. }));
        host.valid_image = true;
        // startup sound: readable and ≤ 30 s
        host.files.push("/m/tune.wav".into());
        assert_eq!(startup_sound_result(&mut host, Some("/m/tune.wav")), ThemeFileOutcome::Chosen("/m/tune.wav".into()));
        host.seconds = Some(30.5);
        assert!(matches!(startup_sound_result(&mut host, Some("/m/tune.wav")), ThemeFileOutcome::Message { ref text, .. } if text.contains("30 seconds")));
        host.seconds = None;
        assert!(matches!(startup_sound_result(&mut host, Some("/m/tune.wav")), ThemeFileOutcome::Message { .. }));
        // save-preset naming
        assert_eq!(save_preset_initial_name("LYNX"), "My theme");
        assert_eq!(save_preset_initial_name("Mine"), "Mine");
        assert_eq!(save_preset_name("LYNX", "  Mine  ", true), Some("Mine".into()));
        assert_eq!(save_preset_name("LYNX", "Mine", false), None);
        assert_eq!(save_preset_name("LYNX", "  ", true), None);
        assert_eq!(preset_file_path("/ut", "a/b:c"), "/ut/a_b_c.lynxtheme");
    }

    #[test]
    fn a_drag_starts_after_three_pixels() {
        let mut d = DragState::default();
        d.begin(100, 100);
        assert!(!d.update(101, 101));
        assert!(!d.active);
        assert!(!d.update(102, 100));
        assert!(d.update(103, 100)); // crosses 3
        assert!(d.active);
        assert_eq!(d.delta, (3, 0));
        assert!(!d.update(104, 100)); // already dragging
        d.end();
        assert!(!d.active);
        // vertical also counts
        d.begin(0, 0);
        assert!(d.update(0, -3));
    }

    // SettingsPages.cpp Rows::h
    #[test]
    fn rows_grow_with_the_text_size_but_never_shrink() {
        assert_eq!(scaled_row_height(26, 100), 26);
        assert_eq!(scaled_row_height(26, 150), 39);
        assert_eq!(scaled_row_height(24, 125), 30);
        assert_eq!(scaled_row_height(18, 133), 24);
        // under 100 % the rows keep their height
        assert_eq!(scaled_row_height(26, 80), 26);
        assert_eq!(scaled_row_height(26, 0), 26);
    }

    // SettingsPages.cpp Rows (the cursor)
    #[test]
    fn rows_place_sections_controls_and_full_rows() {
        use crate::dialogs::Rect;
        let mut r = Rows::new(400);
        assert_eq!(r.area, Rect { x: 20, y: 14, w: 360, h: 100000 });
        assert_eq!((r.y, r.bottom()), (14, 28));
        // the first section has no 10 px above it; the next one does
        assert_eq!(r.section(true, 100), Rect { x: 20, y: 14, w: 360, h: 24 });
        assert_eq!(r.y, 43);
        assert_eq!(r.section(false, 150), Rect { x: 20, y: 53, w: 360, h: 36 });
        assert_eq!(r.y, 94);
        // a full row and an indented one
        let mut f = Rows::new(400);
        assert_eq!(f.full(26, 100), Rect { x: 20, y: 14, w: 360, h: 26 });
        assert_eq!(f.y, 45);
        assert_eq!(f.indented(26, 100), Rect { x: 210, y: 45, w: 170, h: 26 });
        // a caption beside its control; a control width of 0 fills the rest
        let mut c = Rows::new(400);
        assert_eq!(
            c.row(false, 260, 26, 100),
            RowPlacement {
                label: Rect { x: 20, y: 14, w: 190, h: 26 },
                label_on_own_line: false,
                control: Rect { x: 210, y: 14, w: 260, h: 26 },
            }
        );
        assert_eq!(c.y, 45);
        assert_eq!(c.row(false, 0, 26, 100).control.w, 170);
        // a long caption goes above the control
        let mut w = Rows::new(400);
        let wide = w.row(true, 260, 26, 100);
        assert_eq!(wide.label, Rect { x: 20, y: 14, w: 360, h: 18 });
        assert!(wide.label_on_own_line);
        assert_eq!(wide.control, Rect { x: 210, y: 32, w: 260, h: 26 });
        assert_eq!(w.y, 63);
    }

    // SettingsPages.cpp Rows::indentedNote / note
    #[test]
    fn notes_take_the_height_their_text_needs() {
        use crate::dialogs::Rect;
        // at 100 % a note that fits keeps the ordinary row
        let mut r = Rows::new(400);
        assert_eq!(r.indented_note(26, true, 0, 0, 100, |w| { assert_eq!(w, 170); 10.0 }), Rect { x: 210, y: 14, w: 170, h: 26 });
        assert_eq!(r.y, 45);
        // one that needs more gets it
        let mut r = Rows::new(400);
        assert_eq!(r.indented_note(26, false, 4, 2, 100, |w| { assert_eq!(w, 356); 40.2 }), Rect { x: 20, y: 14, w: 360, h: 45 });
        assert_eq!(r.y, 64);
        // a larger text size always measures
        let mut r = Rows::new(400);
        assert_eq!(r.indented_note(26, true, 0, 0, 150, |_| 1.0), Rect { x: 210, y: 14, w: 170, h: 39 });
        // a note: min height, or the layout's + border + 1, lifted
        let mut r = Rows::new(400);
        assert_eq!(r.note(26, 3, true, 4, 2, 100, |w| { assert_eq!(w, 166); 10.0 }), Rect { x: 210, y: 11, w: 170, h: 26 });
        assert_eq!(r.y, 45);
        let mut r = Rows::new(400);
        assert_eq!(r.note(26, 3, false, 4, 2, 100, |_| 40.2), Rect { x: 20, y: 11, w: 360, h: 44 });
        assert_eq!(r.y, 63);
    }

    // SettingsPages.cpp ExtrasPage::linesOf / widthOf
    #[test]
    fn the_extras_page_sizes_its_buttons_and_wraps_its_notes() {
        assert_eq!(extras_note_width(200, 4), 192);
        assert_eq!(extras_note_width(20, 4), 40); // the 40 px floor
        assert_eq!(extras_note_width(200, 20), 178); // borders + 2, at least 8
        assert_eq!(extras_note_width(20, 20), 40);
        assert_eq!(extras_note_lines(200, 4, |w| { assert_eq!(w, 192); 3 }), 3);
        assert_eq!(extras_note_lines(200, 4, |_| 0), 1); // always a line
        assert_eq!(extras_button_width(0, 100), 90);
        assert_eq!(extras_button_width(100, 100), 128);
        assert_eq!(extras_button_width(500, 100), 420);
        assert_eq!(extras_button_width(500, 150), 528);
        assert_eq!(extras_button_width(1000, 150), 630);
    }

    // SettingsPages.cpp AudioPage::driverDisplayName
    #[test]
    fn a_driver_type_gets_its_friendly_name() {
        assert_eq!(driver_display_name("Windows Audio"), "Windows Audio (shared)");
        assert_eq!(driver_display_name("Windows Audio (Low Latency Mode)"), "Windows Audio (shared, low-latency period)");
        assert_eq!(driver_display_name("Windows Audio (Exclusive Mode)"), "Windows Audio (exclusive, lowest latency)");
        assert_eq!(driver_display_name("DirectSound"), "DirectSound (legacy)");
        assert_eq!(driver_display_name("ASIO"), "ASIO");
        assert_eq!(driver_display_name("LYNX ASIO"), "LYNX ASIO (built in)");
        assert_eq!(driver_display_name("CoreAudio"), "Core Audio");
        assert_eq!(driver_display_name("ALSA"), "ALSA");
        assert_eq!(driver_display_name("JACK"), "JACK / PipeWire");
        assert_eq!(driver_display_name("PipeWire"), "PipeWire (native)");
        // an unknown type keeps its own name
        assert_eq!(driver_display_name("Some Driver"), "Some Driver");
    }

    // SettingsPages.cpp AudioPage::driverExplanation
    #[test]
    fn a_driver_explains_what_it_does_and_its_period() {
        let none = DriverFacts::default();
        assert_eq!(driver_explanation("Some Driver", &none), "");
        // shared: the device's period, else the 480-sample default, at 48 kHz
        let shared = driver_explanation("Windows Audio", &none);
        assert!(shared.starts_with("Other programs keep their sound."));
        assert!(shared.contains("steps of 10.0 ms"));
        let device = DriverFacts {
            device: DriverDevice { has_device: true, sample_rate: 44100.0, default_buffer_size: 441, available_buffer_sizes: 3 },
            packaged: false,
        };
        assert!(driver_explanation("Windows Audio", &device).contains("steps of 10.0 ms"));
        let device960 = DriverFacts { device: DriverDevice { default_buffer_size: 960, ..device.device }, ..device };
        assert!(driver_explanation("Windows Audio", &device960).contains("steps of 21.8 ms"));
        // low latency: with one available period it says the device stays there
        let stays = DriverFacts { device: DriverDevice { available_buffer_sizes: 1, ..device.device }, ..device };
        assert!(driver_explanation("Windows Audio (Low Latency Mode)", &stays).contains("it stays at 10.0 ms"));
        assert_eq!(
            driver_explanation("Windows Audio (Low Latency Mode)", &device),
            "Shared like the normal mode, but asks Windows for a shorter mixing period. Only some drivers support it."
        );
        // the fixed texts
        assert!(driver_explanation("DirectSound", &none).starts_with("Old Windows audio path"));
        assert!(driver_explanation("ASIO", &none).contains("LYNX ASIO, FL Studio ASIO and ASIO4ALL"));
        assert!(driver_explanation("CoreAudio", &none).starts_with("macOS's own audio system"));
        assert!(driver_explanation("ALSA", &none).contains("\"hw:\" device"));
        assert!(driver_explanation("JACK", &none).contains("package pipewire-jack"));
        assert!(driver_explanation("PipeWire", &none).contains("qpwgraph"));
        assert!(driver_explanation("Windows Audio (Exclusive Mode)", &none).contains("uses the device alone"));
        // LYNX ASIO: the Store build points at the installer, the other at the registration
        let packaged = DriverFacts { packaged: true, ..none };
        assert!(driver_explanation("LYNX ASIO", &packaged).contains("install LYNX SHARE from lynx-share.com"));
        assert!(driver_explanation("LYNX ASIO", &none).contains("Register LYNX ASIO"));
    }

    #[test]
    fn every_page_has_its_fields_and_the_rules_show_and_enable() {
        let ctx = PageContext::default();
        for page in SettingsPage::ALL {
            assert!(!page_fields(page, &ctx).is_empty(), "{page:?}");
        }
        let field = |page, id: &str, ctx: &PageContext| page_fields(page, ctx).into_iter().find(|f| f.id == id).unwrap();
        // General: the hooks
        assert!(field(SettingsPage::General, "remoteControl", &ctx).enabled);
        let no_set = PageContext { set_general: false, ..ctx.clone() };
        assert!(!field(SettingsPage::General, "remoteControl", &no_set).enabled);
        // autosave keep only with an interval
        assert!(field(SettingsPage::General, "autosaveKeep", &ctx).enabled);
        assert!(!field(SettingsPage::General, "autosaveKeep", &PageContext { autosave_minutes: 0, ..ctx.clone() }).enabled);
        // the longest backup wait only while backups wait
        assert!(field(SettingsPage::General, "backupLongestWait", &ctx).enabled);
        assert!(!field(SettingsPage::General, "backupLongestWait", &PageContext { backup_waits_for_quiet: false, ..ctx.clone() }).enabled);
        // the font reset only off the default font
        assert!(!field(SettingsPage::General, "fontReset", &ctx).enabled);
        assert!(field(SettingsPage::General, "fontReset", &PageContext { font_is_default: false, ..ctx.clone() }).enabled);
        // the translation invitation only for a new translation
        assert!(!field(SettingsPage::General, "translationLink", &ctx).visible);
        assert!(field(SettingsPage::General, "translationLink", &PageContext { new_translation: true, ..ctx.clone() }).visible);
        // platform-only rows
        assert!(!field(SettingsPage::General, "macMenuBar", &ctx).visible);
        assert!(field(SettingsPage::General, "macMenuBar", &PageContext { platform: Platform::Macos, ..ctx.clone() }).visible);
        assert!(!field(SettingsPage::General, "gpuRendering", &ctx).visible);
        assert!(field(SettingsPage::General, "gpuRendering", &PageContext { platform: Platform::Windows, ..ctx.clone() }).visible);
        // the AppImage menu entry only when it is not in the menu already
        assert!(!field(SettingsPage::General, "menuEntry", &ctx).visible);
        let appimage = PageContext { running_as_appimage: true, ..ctx.clone() };
        assert!(field(SettingsPage::General, "menuEntry", &appimage).visible);
        assert!(!field(SettingsPage::General, "menuEntry", &PageContext { appimage_in_menu: true, ..appimage }).visible);
        // Audio: the device's buttons, the resampling note from the heavy setting
        assert!(field(SettingsPage::Audio, "devicePanel", &ctx).enabled);
        assert!(!field(SettingsPage::Audio, "devicePanel", &PageContext { device_has_control_panel: false, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Audio, "deviceTest", &PageContext { device_selected: false, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Audio, "measureLatency", &PageContext { ping_inputs: 0, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Audio, "resamplingNote", &ctx).visible);
        assert!(field(SettingsPage::Audio, "resamplingNote", &PageContext { interpolation: 9, ..ctx.clone() }).visible);
        // MIDI: rows by the input, the zone only with MPE, the master sync's parts
        assert!(!field(SettingsPage::Midi, "inputControls", &PageContext { midi_input_enabled: false, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Midi, "mpeZone", &ctx).visible);
        assert!(field(SettingsPage::Midi, "mpeZone", &PageContext { mpe_zone: true, ..ctx.clone() }).visible);
        assert!(!field(SettingsPage::Midi, "masterSyncType", &PageContext { master_sync: false, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Midi, "removeLink", &ctx).enabled);
        assert!(field(SettingsPage::Midi, "removeLink", &PageContext { selected_link: true, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Midi, "removeAllLinks", &ctx).enabled);
        // Theme: remove only with an image
        assert!(!field(SettingsPage::Theme, "imageRemove", &ctx).enabled);
        assert!(field(SettingsPage::Theme, "imageRemove", &PageContext { image_set: true, ..ctx.clone() }).enabled);
        // Files: selection and path
        assert!(!field(SettingsPage::Files, "removeFolder", &ctx).enabled);
        assert!(field(SettingsPage::Files, "removeFolder", &PageContext { selected_folder: true, ..ctx.clone() }).enabled);
        assert!(!field(SettingsPage::Files, "resetTemplates", &PageContext { templates_folder_nonempty: false, ..ctx.clone() }).enabled);
    }

    #[test]
    fn settings_tab_geometry_hit_test_and_dimming() {
        assert_eq!(tab_length(50.4, false), 76);
        assert_eq!(tab_length(50.6, true), 51 + 26 + TAB_GROUP_GAP);
        assert!(tab_hit_test(0, false));
        assert!(!tab_hit_test(11, true));
        assert!(tab_hit_test(12, true));
        assert_eq!(tab_text_alpha_multiplier(-1), 1.0);
        assert_eq!(tab_text_alpha_multiplier(0), 0.35);
        assert_eq!(tab_text_alpha_multiplier(3), 1.0);
    }

    // SettingsDialog.cpp SettingsTab::paintButton
    #[test]
    fn the_settings_tab_paints_its_area_and_dims_without_a_match() {
        use crate::dialogs::Rect;
        let active = Rect { x: 100, y: 0, w: 80, h: 30 };
        let front = tab_paint(active, TAB_GROUP_GAP, true, false, false, -1);
        assert_eq!(front.area, Rect { x: 112, y: 0, w: 68, h: 30 });
        assert_eq!(front.bg, Some((Rect { x: 114, y: 3, w: 64, h: 24 }, TabBg::Front)));
        assert_eq!(front.underline, Some(Rect { x: 122, y: 28, w: 48, h: 2 }));
        assert_eq!(front.text_role, TabTextRole::Primary);
        assert_eq!(front.text_alpha, 1.0);
        assert_eq!(front.text_bounds, Rect { x: 116, y: 0, w: 60, h: 30 });
        // not front: the hover/press background, no underline; hover fades the primary text
        let over = tab_paint(active, TAB_GROUP_GAP, false, true, false, 2);
        assert_eq!(over.bg, Some((Rect { x: 114, y: 3, w: 64, h: 24 }, TabBg::Other)));
        assert_eq!(over.underline, None);
        assert_eq!(over.text_role, TabTextRole::PrimaryFaded);
        assert_eq!(over.text_alpha, 0.85);
        // nothing over it: no background, secondary text
        let plain = tab_paint(active, TAB_GROUP_GAP, false, false, false, 1);
        assert_eq!(plain.bg, None);
        assert_eq!(plain.text_role, TabTextRole::Secondary);
        // a search with no match dims the text (on top of the hover fade)
        assert_eq!(tab_paint(active, TAB_GROUP_GAP, true, false, false, 0).text_alpha, 0.35);
        assert!((tab_paint(active, TAB_GROUP_GAP, false, true, false, 0).text_alpha - 0.2975).abs() < 1e-6);
    }

    #[test]
    fn info_page_normalization_genres_and_working_time() {
        assert_eq!(INFO_PAGE_MINIMUM_HEIGHT, 376);
        assert_eq!(COMMON_GENRES.len(), 33);
        assert_eq!(COMMON_GENRES.first(), Some(&"Ambient"));
        assert_eq!(COMMON_GENRES.last(), Some(&"Trap"));

        let raw = ProjectInfoFields {
            title: "  Night Drive  ".into(),
            author: "\tLYNX\n".into(),
            genre: " Synthwave ".into(),
            url: " https://example.com ".into(),
            comments: "  line 1\r\nline 2  \r\n".into(),
            show_on_open: true,
        };
        let norm = raw.normalized();
        assert_eq!(norm.title, "Night Drive");
        assert_eq!(norm.author, "LYNX");
        assert_eq!(norm.genre, "Synthwave");
        assert_eq!(norm.url, "https://example.com");
        assert_eq!(norm.comments, "  line 1\nline 2");
        assert!(norm.show_on_open);

        assert_eq!(
            format_working_time(None, 3725),
            "Created: \u{2014}    Working time: 1:02:05"
        );
        assert_eq!(
            format_working_time(Some("2026-12-13 10:00"), 65),
            "Created: 2026-12-13 10:00    Working time: 0:01:05"
        );
    }
}

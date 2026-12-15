//! The dialogs' model: the semitones box, and FL's messages LYNX shows with their "don't show again"
//! list. Port of the pure parts of `src/ui/Dialogs.cpp` (the windows themselves are host glue).

use std::collections::BTreeSet;

/// The semitones typed in the transpose box: a signed whole number, clamped to 1000 (each note is
/// clamped anyway); 0 for anything else.
pub fn transpose_semitones(typed: &str) -> i32 {
    let text = typed.trim();
    let mut rest = text;
    let negative = rest.starts_with('-');
    if negative || rest.starts_with('+') {
        rest = &rest[1..];
    }
    if rest.is_empty() || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    let value = rest.parse::<i64>().unwrap_or(0).min(1000) as i32;
    if negative { -value } else { value }
}

/// One of FL's messages that can be shown or hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

/// FL's entries LYNX shows (the rest of FL's list belongs to features with their own setting in LYNX).
pub fn message_entries() -> &'static [MessageEntry] {
    &[
        MessageEntry { id: "DeleteMixerTrack", label: "Delete mixer track", category: "File/Data" },
        MessageEntry { id: "TrimUnusedMixerTracks", label: "Trim unused mixer tracks", category: "File/Data" },
        MessageEntry { id: "DeletePlugin", label: "Delete plugin", category: "File/Data" },
        MessageEntry { id: "BrowserDeleteFile", label: "Delete file in Browser warning", category: "File/Data" },
        MessageEntry { id: "RecAutoSwitchExternalInput", label: "Auto switch to external input only", category: "Audio" },
    ]
}

/// The ids of the messages hidden with "don't show again".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HiddenMessages {
    hidden: BTreeSet<String>,
}

impl HiddenMessages {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shown(&self, id: &str) -> bool {
        !self.hidden.contains(id)
    }

    /// Whether the state changed.
    pub fn set_shown(&mut self, id: &str, show: bool) -> bool {
        if show == self.shown(id) {
            return false;
        }
        if show {
            self.hidden.remove(id);
        } else {
            self.hidden.insert(id.to_string());
        }
        true
    }

    /// The hidden ids, comma separated (the saved text).
    pub fn hidden_list(&self) -> String {
        self.hidden.iter().cloned().collect::<Vec<_>>().join(",")
    }

    pub fn set_hidden_list(&mut self, list: &str) {
        self.hidden.clear();
        for id in list.split(',') {
            let id = id.trim();
            if !id.is_empty() {
                self.hidden.insert(id.to_string());
            }
        }
    }

    /// The manage menu's rows: a section heading before each category, then its messages with
    /// whether they are shown.
    pub fn menu_rows(&self) -> Vec<MenuRow> {
        let mut rows = Vec::new();
        let mut heading = "";
        for e in message_entries() {
            if heading != e.category {
                heading = e.category;
                rows.push(MenuRow::Heading(heading));
            }
            rows.push(MenuRow::Message(e.id, self.shown(e.id)));
        }
        rows
    }

    /// "Show all" / "Show none".
    pub fn show_all(&mut self) {
        for e in message_entries() {
            self.set_shown(e.id, true);
        }
    }

    pub fn show_none(&mut self) {
        for e in message_entries() {
            self.set_shown(e.id, false);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuRow {
    Heading(&'static str),
    /// the message's id and whether it is shown (ticked)
    Message(&'static str, bool),
}

// --- the dialog window's model ------------------------------------------------------------------

/// The frame's sizes (DialogFrame.h).
/// FL's message text width and the row under it: as wide as the text and its sign.
pub const FL_MESSAGE_TEXT_WIDTH: i32 = 380;

pub fn fl_message_row_width(has_icon: bool) -> i32 {
    FL_MESSAGE_TEXT_WIDTH + if has_icon { 46 } else { 0 }
}

/// How FL's message window places its buttons: two or fewer in a row (Return on the first, Escape on
/// the last), three or more stacked one under the other (Escape gives 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlMessageButtons {
    Row { return_index: Option<usize>, escape_index: Option<usize> },
    Stacked,
}

pub fn fl_message_buttons(count: usize) -> FlMessageButtons {
    if count > 2 {
        return FlMessageButtons::Stacked;
    }
    FlMessageButtons::Row {
        return_index: (count > 0).then_some(0),
        escape_index: count.checked_sub(1).filter(|_| count > 1),
    }
}

/// The exclusive choice FL's message opens with: clamped into the options (None when there are none).
pub fn fl_message_option(option: i32, count: usize) -> Option<usize> {
    if count == 0 {
        None
    } else {
        Some(option.clamp(0, count as i32 - 1) as usize)
    }
}

/// The choice a message answers with: the ticked one, else the first (0).
pub fn fl_message_chosen_option(selected: &[bool]) -> usize {
    selected.iter().position(|on| *on).unwrap_or(0)
}

pub const DIALOG_TITLE_ROW_HEIGHT: i32 = 44;
pub const DIALOG_ACCENT_STRIP: i32 = 3;
pub const DIALOG_PADDING: i32 = 24;
pub const DIALOG_BUTTON_HEIGHT: i32 = 28;
pub const DIALOG_MIN_BUTTON_WIDTH: i32 = 76;
pub const DIALOG_BUTTON_GAP: i32 = 8;

/// What the host measures and opens: the only JUCE parts left.
pub trait DialogHost {
    /// The width of a button's text in the body font (bold when primary).
    fn measure_button_text(&self, text: &str, primary: bool) -> i32;
    /// The width of one word of the sentence.
    fn measure_word(&self, word: &str) -> i32;
    /// The wrapped height of the sentence at `width`.
    fn measure_text_height(&self, text: &str, width: i32) -> i32;
    /// Opens the window (JUCE's AlertWindow).
    fn open(&mut self, model: &DialogModel, layout: &DialogLayout);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogButton {
    pub text: String,
    pub result: i32,
    pub primary: bool,
    pub cancels: bool,
    /// more letters that press it, lower case
    pub aliases: String,
    /// the underlined character of the text (-1: none)
    pub letter_index: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// a text editor / combo box: as wide as the sentence, its label above it
    Field { label: String },
    /// a component shown under the sentence, centred, its size kept
    Content { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogPart {
    pub kind: PartKind,
    pub width: i32,
    pub height: i32,
}

/// The round sign at the sentence's left (`paintSentence`): ? / i / !, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogIcon {
    #[default]
    None,
    Question,
    Info,
    Warning,
}

impl DialogIcon {
    pub fn glyph(self) -> Option<&'static str> {
        match self {
            DialogIcon::None => None,
            DialogIcon::Question => Some("?"),
            DialogIcon::Info => Some("i"),
            DialogIcon::Warning => Some("!"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogModel {
    pub title: String,
    /// the narrowest window
    pub min_width: i32,
    pub has_icon: bool,
    /// the sign shown with the sentence (derived from `has_icon` unless set explicitly)
    pub icon: DialogIcon,
    /// FL's message windows keep the order the buttons were added in
    pub as_added: bool,
    pub sentence: String,
    pub buttons: Vec<DialogButton>,
    pub parts: Vec<DialogPart>,
    pub buttons_centred: bool,
}

impl DialogModel {
    pub fn new(title: &str, min_width: i32, has_icon: bool) -> Self {
        DialogModel {
            title: title.to_string(),
            min_width,
            has_icon,
            icon: if has_icon { DialogIcon::Question } else { DialogIcon::None },
            as_added: false,
            sentence: String::new(),
            buttons: Vec::new(),
            parts: Vec::new(),
            buttons_centred: false,
        }
    }

    pub fn set_sentence(&mut self, text: &str) {
        self.sentence = text.to_string();
    }

    /// Sets the sign at the sentence (and whether the window has a sign at all).
    pub fn set_icon(&mut self, icon: DialogIcon) {
        self.icon = icon;
        self.has_icon = icon != DialogIcon::None;
    }

    /// Adds a button and gives it the access letter: its first letter or digit no other button
    /// (letter or alias) took.
    pub fn add_button(&mut self, text: &str, result: i32, primary: bool, cancels: bool, aliases: &str) -> usize {
        let index = self.buttons.len();
        let mut letter_index = -1;
        for (i, c) in text.chars().enumerate() {
            if !c.is_alphanumeric() {
                continue;
            }
            let c = c.to_ascii_lowercase();
            let taken = self.buttons.iter().any(|other| {
                let other_letter = usize::try_from(other.letter_index)
                    .ok()
                    .and_then(|i| other.text.chars().nth(i))
                    .map(|c| c.to_ascii_lowercase());
                other_letter == Some(c) || other.aliases.contains(c)
            });
            if !taken {
                letter_index = i as i32;
                break;
            }
        }
        self.buttons.push(DialogButton {
            text: text.to_string(),
            result,
            primary,
            cancels,
            aliases: aliases.to_ascii_lowercase(),
            letter_index,
        });
        index
    }

    /// The button's access letter.
    pub fn letter(&self, index: usize) -> Option<char> {
        let b = self.buttons.get(index)?;
        let i = usize::try_from(b.letter_index).ok()?;
        b.text.chars().nth(i).map(|c| c.to_ascii_lowercase())
    }

    /// The order the buttons show in, as indices.
    pub fn ordered_buttons(&self) -> Vec<i32> {
        let count = self.buttons.len() as i32;
        let return_index = self.buttons.iter().position(|b| b.primary).map(|i| i as i32).unwrap_or(-1);
        let escape_index = self.buttons.iter().position(|b| b.cancels).map(|i| i as i32).unwrap_or(-1);
        let primary = crate::dialog_rules::primary_button(count, return_index, escape_index);
        crate::dialog_rules::button_order(count, primary, escape_index, self.as_added)
    }

    /// The button index Return accents (the primary, else the first when there is no Escape-first rule).
    pub fn primary_button(&self) -> i32 {
        let count = self.buttons.len() as i32;
        let return_index = self.buttons.iter().position(|b| b.primary).map(|i| i as i32).unwrap_or(-1);
        let escape_index = self.buttons.iter().position(|b| b.cancels).map(|i| i as i32).unwrap_or(-1);
        crate::dialog_rules::primary_button(count, return_index, escape_index)
    }

    /// What a key does: Return presses the primary, Escape the cancel button (else closes with 0), a
    /// letter (without Ctrl/Alt) presses the button that has it.
    pub fn key_action(&self, key: DialogKey) -> KeyAction {
        match key {
            DialogKey::Return => {
                let p = self.primary_button();
                if p >= 0 { KeyAction::Press(p as usize) } else { KeyAction::None }
            }
            DialogKey::Escape => {
                if let Some(i) = self.buttons.iter().position(|b| b.cancels) {
                    KeyAction::Press(i)
                } else {
                    KeyAction::Dismiss(0)
                }
            }
            DialogKey::Char(c) => {
                let c = c.to_ascii_lowercase();
                for (i, b) in self.buttons.iter().enumerate() {
                    if self.letter(i) == Some(c) || b.aliases.contains(c) {
                        return KeyAction::Press(i);
                    }
                }
                KeyAction::None
            }
            DialogKey::Other => KeyAction::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKey {
    Return,
    Escape,
    Char(char),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Press(usize),
    Dismiss(i32),
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedButton {
    pub index: usize,
    pub bounds: Rect,
}

/// A part at its placed bounds, with its label above it when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPart {
    pub index: usize,
    pub kind: PartKind,
    pub bounds: Rect,
    pub label: Option<(Rect, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogLayout {
    pub width: i32,
    pub height: i32,
    pub text_area: Option<Rect>,
    /// where the parts end (their last gap included)
    pub content_bottom: i32,
    pub buttons: Vec<PlacedButton>,
    pub parts: Vec<PlacedPart>,
    pub scroll: crate::dialog_rules::ScrollArea,
}

impl DialogModel {
    pub fn layout(&self, host: &impl DialogHost, parent_height: Option<i32>) -> DialogLayout {
        let padding = DIALOG_PADDING;
        let row = self.ordered_buttons();
        let mut sizes: Vec<(usize, i32)> = Vec::new();
        let mut row_width = -DIALOG_BUTTON_GAP;
        for &i in &row {
            let b = &self.buttons[i as usize];
            let w = (host.measure_button_text(&b.text, b.primary) + 32).max(DIALOG_MIN_BUTTON_WIDTH);
            sizes.push((i as usize, w));
            row_width += w + DIALOG_BUTTON_GAP;
        }
        let mut width = self.min_width.max(row_width + 2 * padding);
        for p in &self.parts {
            if !matches!(p.kind, PartKind::Field { .. }) {
                width = width.max(p.width + 2 * padding);
            }
        }
        let sign = self.has_icon;
        if !self.sentence.is_empty() {
            let widest = self.sentence.split([' ', '\t', '\r', '\n']).map(|w| host.measure_word(w)).max().unwrap_or(0);
            width = width.max((widest + 4 + 2 * padding + if sign { 46 } else { 0 }).min(720));
        }

        let inner = width - 2 * padding;
        let mut y = DIALOG_TITLE_ROW_HEIGHT + 1 + 20;
        let mut text_area = None;
        if !self.sentence.is_empty() {
            let h = host.measure_text_height(&self.sentence, inner - if sign { 46 } else { 0 }).max(if sign { 32 } else { 0 });
            text_area = Some(Rect { x: padding, y, w: inner, h });
            y += h + 16;
        }
        let mut placed_parts: Vec<PlacedPart> = Vec::new();
        for (index, p) in self.parts.iter().enumerate() {
            let (label_text, is_field) = match &p.kind {
                PartKind::Field { label } => (label.clone(), true),
                PartKind::Content { name } => (name.clone(), false),
            };
            let label = (!label_text.is_empty()).then(|| {
                let rect = Rect { x: padding, y, w: inner, h: 18 };
                y += 18;
                (rect, label_text)
            });
            let (bounds, advance) = if is_field {
                (Rect { x: padding, y, w: p.width.min(inner), h: 26 }, 26 + 10)
            } else {
                (Rect { x: padding + (inner - p.width) / 2, y, w: p.width, h: p.height }, p.height + 10)
            };
            y += advance;
            placed_parts.push(PlacedPart { index, kind: p.kind.clone(), bounds, label });
        }
        y += if self.parts.is_empty() { 8 } else { 10 };
        if !row.is_empty() {
            y += DIALOG_BUTTON_HEIGHT;
        }
        y += 20;
        let mut height = y;
        if let Some(parent) = parent_height {
            if parent > 200 {
                height = height.min(parent - 50);
            }
        }
        let content_bottom = y - 20 - if row.is_empty() { 0 } else { DIALOG_BUTTON_HEIGHT } - 8;
        let button_y = height - 20 - DIALOG_BUTTON_HEIGHT;
        let mut placed = Vec::new();
        if !row.is_empty() {
            let total: i32 = sizes.iter().map(|(_, w)| *w).sum::<i32>() + DIALOG_BUTTON_GAP * (sizes.len() as i32 - 1);
            let mut x = if self.buttons_centred { padding + (inner - total) / 2 } else { width - padding - total };
            for (index, w) in sizes {
                placed.push(PlacedButton { index, bounds: Rect { x, y: button_y, w, h: DIALOG_BUTTON_HEIGHT } });
                x += w + DIALOG_BUTTON_GAP;
            }
        }
        let limit = if placed.is_empty() { height - 20 } else { height - 20 - DIALOG_BUTTON_HEIGHT - 8 };
        let scroll = crate::dialog_rules::scroll_area(DIALOG_TITLE_ROW_HEIGHT + 1, content_bottom, limit);
        DialogLayout { width, height, text_area, content_bottom, buttons: placed, parts: placed_parts, scroll }
    }
}

// --- the window's construction ----------------------------------------------------------------------

/// One run of the sentence: plain text, or the accent run (the file name, or FL's `|accented|` words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentenceRun {
    pub text: String,
    pub accent: bool,
}

/// Splits a sentence into its runs: a `{0}` names the accent run `name` (the confirm habit),
/// otherwise `|bar-delimited|` words alternate plain/accent, as FL's message windows do.
pub fn sentence_runs(text: &str, name: &str) -> Vec<SentenceRun> {
    if let Some(at) = text.find("{0}") {
        let mut runs = Vec::new();
        if at > 0 {
            runs.push(SentenceRun { text: text[..at].to_string(), accent: false });
        }
        runs.push(SentenceRun { text: name.to_string(), accent: true });
        let rest = &text[at + 3..];
        if !rest.is_empty() {
            runs.push(SentenceRun { text: rest.to_string(), accent: false });
        }
        return runs;
    }
    text.split('|')
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(i, part)| SentenceRun { text: part.to_string(), accent: i % 2 == 1 })
        .collect()
}

/// The round sign at the sentence: a 32 px box, its glyph (? / i / !) and its tone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignPlacement {
    pub bounds: Rect,
    pub glyph: &'static str,
    pub tone: DialogIcon,
}

/// A button as the constructed window shows it: its result, access letter index, bounds, and the
/// one accent (secondary) styling — exactly one button is the accent, the Return default (SG-21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowButton {
    pub index: usize,
    pub text: String,
    pub result: i32,
    pub primary: bool,
    pub cancels: bool,
    pub letter_index: i32,
    pub bounds: Rect,
    pub accent: bool,
}

/// Everything the host needs to build the window: the frame, the title row and body, the sentence
/// runs and sign, the placed parts and the buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogWindowSpec {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub frame: FrameDecisions,
    pub title_row: Rect,
    pub body: Rect,
    pub sentence: Vec<SentenceRun>,
    pub sign: Option<SignPlacement>,
    pub parts: Vec<PlacedPart>,
    pub buttons: Vec<WindowButton>,
    /// `keepAboveMainWindow`: every dialog floats above the main window.
    pub keep_above_main_window: bool,
}

/// Builds the spec from a model and its layout: the title row under the 3 px strip, the body under
/// the divider, and the sign 32 px wide with a 14 px gap before the sentence (46 reserved).
pub fn build_window(model: &DialogModel, layout: &DialogLayout, kind: DialogKind, name: &str) -> DialogWindowSpec {
    let title_row = Rect { x: 0, y: DIALOG_ACCENT_STRIP, w: layout.width, h: DIALOG_TITLE_ROW_HEIGHT - DIALOG_ACCENT_STRIP };
    let body = Rect { x: 0, y: DIALOG_TITLE_ROW_HEIGHT + 1, w: layout.width, h: (layout.height - DIALOG_TITLE_ROW_HEIGHT - 1).max(0) };
    let sign = match (model.icon.glyph(), layout.text_area) {
        (Some(glyph), Some(area)) => Some(SignPlacement { bounds: Rect { x: area.x, y: area.y, w: 32, h: 32 }, glyph, tone: model.icon }),
        _ => None,
    };
    let primary = model.primary_button();
    let buttons = layout
        .buttons
        .iter()
        .map(|placed| {
            let b = &model.buttons[placed.index];
            WindowButton {
                index: placed.index,
                text: b.text.clone(),
                result: b.result,
                primary: b.primary,
                cancels: b.cancels,
                letter_index: b.letter_index,
                bounds: placed.bounds,
                accent: placed.index as i32 == primary,
            }
        })
        .collect();
    DialogWindowSpec {
        title: model.title.clone(),
        width: layout.width,
        height: layout.height,
        frame: frame_decisions(kind),
        title_row,
        body,
        sentence: sentence_runs(&model.sentence, name),
        sign,
        parts: layout.parts.clone(),
        buttons,
        keep_above_main_window: true,
    }
}

/// The window's life: it is modal while open, then closes with a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalState {
    Opening,
    Modal,
    Closing,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogRuntime {
    pub state: ModalState,
    /// how many dialogs are open (this one included); input below the top is blocked
    pub stack_depth: i32,
    /// the button with the keyboard focus, -1: none
    pub focused: i32,
    pub result: Option<i32>,
    /// "don't ask again" was ticked
    pub remembered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKeyOutcome {
    Pressed(usize),
    Dismissed(i32),
    Ignored,
}

impl DialogRuntime {
    pub fn new(parent_depth: i32) -> Self {
        DialogRuntime { state: ModalState::Modal, stack_depth: parent_depth + 1, focused: 0, result: None, remembered: false }
    }

    /// The first frame is on screen.
    pub fn shown(&mut self) {
        if self.state == ModalState::Opening {
            self.state = ModalState::Modal;
        }
    }

    /// Return / Escape / an access letter; a disabled button does nothing.
    pub fn key(&mut self, model: &DialogModel, key: DialogKey, enabled: &[bool]) -> DialogKeyOutcome {
        if self.state != ModalState::Modal {
            return DialogKeyOutcome::Ignored;
        }
        match model.key_action(key) {
            KeyAction::Press(i) => {
                if !enabled.get(i).copied().unwrap_or(true) {
                    return DialogKeyOutcome::Ignored;
                }
                self.focused = i as i32;
                DialogKeyOutcome::Pressed(i)
            }
            KeyAction::Dismiss(result) => {
                self.exit(result);
                DialogKeyOutcome::Dismissed(result)
            }
            KeyAction::None => DialogKeyOutcome::Ignored,
        }
    }

    /// A button's result: the window starts closing.
    pub fn exit(&mut self, result: i32) {
        if self.state == ModalState::Modal {
            self.result = Some(result);
            self.state = ModalState::Closing;
        }
    }

    pub fn finish_close(&mut self) {
        if self.state == ModalState::Closing {
            self.state = ModalState::Closed;
            self.stack_depth = 0;
        }
    }

    /// Whether input below this window is blocked (a modal dialog always is).
    pub fn blocks_input(&self) -> bool {
        self.state == ModalState::Modal
    }

    /// A window just constructed, before its first frame: opening, focused on the Return button.
    pub fn opening(model: &DialogModel, parent_depth: i32) -> Self {
        DialogRuntime { state: ModalState::Opening, stack_depth: parent_depth + 1, focused: model.primary_button().max(0), result: None, remembered: false }
    }
}

/// Constructs and opens a dialog window in one call: lay it out, build its spec, let the host open
/// it, and start its life at Opening (the first frame, `DialogRuntime::shown`, makes it modal).
pub fn open_dialog(
    host: &mut impl DialogHost,
    model: &DialogModel,
    kind: DialogKind,
    name: &str,
    parent_height: Option<i32>,
    parent_depth: i32,
) -> (DialogWindowSpec, DialogRuntime) {
    let layout = model.layout(host, parent_height);
    let spec = build_window(model, &layout, kind, name);
    host.open(model, &layout);
    (spec, DialogRuntime::opening(model, parent_depth))
}

/// What the dialog frame draws and how it stacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameDecisions {
    /// rounded corners (a card in the main window) or square (a top-level window)
    pub rounded: bool,
    pub shadow: bool,
    /// the dim behind it
    pub dim: bool,
    /// the brand's 3 px strip on top
    pub accent_strip: bool,
    /// the accent outline instead (the tour's coachmark)
    pub accent_outline: bool,
    /// above the main window or inside it
    pub top_level: bool,
}

pub fn frame_decisions(kind: DialogKind) -> FrameDecisions {
    match kind {
        DialogKind::Window => FrameDecisions { rounded: false, shadow: false, dim: false, accent_strip: true, accent_outline: false, top_level: true },
        DialogKind::Overlay => FrameDecisions { rounded: true, shadow: true, dim: true, accent_strip: true, accent_outline: false, top_level: false },
        DialogKind::Coach => FrameDecisions { rounded: true, shadow: true, dim: true, accent_strip: false, accent_outline: true, top_level: false },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    Window,
    Overlay,
    Coach,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semitones_take_a_signed_whole_number_and_clamp() {
        assert_eq!(transpose_semitones("12"), 12);
        assert_eq!(transpose_semitones(" +12 "), 12);
        assert_eq!(transpose_semitones("-12"), -12);
        assert_eq!(transpose_semitones("+0"), 0);
        assert_eq!(transpose_semitones("-0"), 0);
        assert_eq!(transpose_semitones("99999"), 1000);
        assert_eq!(transpose_semitones("-99999"), -1000);
        for bad in ["", "-", "+", "abc", "1.5", "1 2", "--3", "+-3", "12a"] {
            assert_eq!(transpose_semitones(bad), 0, "{bad}");
        }
    }

    #[test]
    fn messages_are_one_list_and_hidden_by_id() {        let entries = message_entries();
        assert_eq!(entries.len(), 5);
        let ids: BTreeSet<&str> = entries.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), entries.len());
        for e in entries {
            assert!(!e.label.is_empty() && !e.category.is_empty());
        }
        let mut h = HiddenMessages::new();
        assert!(entries.iter().all(|e| h.shown(e.id)));
        assert!(!h.set_shown("DeletePlugin", true)); // already shown
        assert!(h.set_shown("DeletePlugin", false));
        assert!(!h.shown("DeletePlugin"));
        assert_eq!(h.hidden_list(), "DeletePlugin");
        // round trip, trimmed and ignoring empty parts
        let mut back = HiddenMessages::new();
        back.set_hidden_list(" DeletePlugin , ,DeleteMixerTrack ");
        assert_eq!(back.hidden_list(), "DeleteMixerTrack,DeletePlugin");
        // the menu groups by category in list order
        let rows = back.menu_rows();
        assert_eq!(rows[0], MenuRow::Heading("File/Data"));
        assert!(rows.contains(&MenuRow::Message("DeletePlugin", false)));
        assert!(rows.contains(&MenuRow::Message("DeleteMixerTrack", false)));
        assert!(rows.contains(&MenuRow::Message("TrimUnusedMixerTracks", true)));
        assert_eq!(rows.last(), Some(&MenuRow::Message("RecAutoSwitchExternalInput", true)));
        // show all / none
        back.show_none();
        let mut sorted: Vec<&str> = entries.iter().map(|e| e.id).collect();
        sorted.sort();
        assert_eq!(back.hidden_list(), sorted.join(","));
        back.show_all();
        assert!(back.hidden_list().is_empty());
    }

    struct Measure;

    impl DialogHost for Measure {
        fn measure_button_text(&self, text: &str, _primary: bool) -> i32 {
            text.chars().count() as i32 * 7
        }
        fn measure_word(&self, word: &str) -> i32 {
            word.chars().count() as i32 * 6
        }
        fn measure_text_height(&self, text: &str, width: i32) -> i32 {
            // one 20 px line per ~width worth of characters
            let per_line = (width / 6).max(1);
            (text.chars().count() as i32 + per_line - 1) / per_line * 20
        }
        fn open(&mut self, _model: &DialogModel, _layout: &DialogLayout) {}
    }

    #[test]
    fn dialog_buttons_order_letters_and_keys() {
        let mut d = DialogModel::new("Save changes?", 460, false);
        d.add_button("Save", 1, true, false, "y");
        d.add_button("Discard", 2, false, false, "n");
        d.add_button("Cancel", 0, false, true, "");
        // LYNX's order: the others, Cancel, the primary at the far right
        assert_eq!(d.ordered_buttons(), vec![1, 2, 0]);
        assert_eq!(d.primary_button(), 0);
        // the access letters are the first untaken letter of each
        assert_eq!(d.letter(0), Some('s'));
        assert_eq!(d.letter(1), Some('d'));
        assert_eq!(d.letter(2), Some('c'));
        // Return: the primary; Escape: the cancel one; letters and FL's aliases
        assert_eq!(d.key_action(DialogKey::Return), KeyAction::Press(0));
        assert_eq!(d.key_action(DialogKey::Escape), KeyAction::Press(2));
        assert_eq!(d.key_action(DialogKey::Char('S')), KeyAction::Press(0));
        assert_eq!(d.key_action(DialogKey::Char('y')), KeyAction::Press(0));
        assert_eq!(d.key_action(DialogKey::Char('n')), KeyAction::Press(1));
        assert_eq!(d.key_action(DialogKey::Char('z')), KeyAction::None);
        assert_eq!(d.key_action(DialogKey::Other), KeyAction::None);
        // no cancel button: Escape closes with 0
        let mut e = DialogModel::new("Notice", 400, true);
        e.add_button("OK", 1, false, false, "");
        assert_eq!(e.key_action(DialogKey::Escape), KeyAction::Dismiss(0));
        // FL's message windows keep their order
        let mut fl = DialogModel::new("Record?", 400, false);
        fl.as_added = true;
        fl.add_button("Yes", 1, true, false, "");
        fl.add_button("No", 0, false, true, "");
        assert_eq!(fl.ordered_buttons(), vec![0, 1]);
        // a box with no Return button still accents its first, unless the first is Escape
        let mut two = DialogModel::new("Crash", 400, false);
        two.add_button("Reload", 1, false, false, "");
        two.add_button("Close", 0, false, true, "");
        assert_eq!(two.primary_button(), 0);
        let mut one = DialogModel::new("Record?", 400, false);
        one.add_button("Cancel", 0, false, true, "");
        assert_eq!(one.primary_button(), -1);
        // a letter already taken by an alias is not underlined again
        let mut t = DialogModel::new("Two", 400, false);
        t.add_button("Alpha", 1, false, false, "b");
        t.add_button("Beta", 2, false, false, "");
        assert_eq!(t.letter(1), Some('e'));
    }

    #[test]
    fn dialog_layout_sizes_places_and_scrolls() {
        let host = Measure;
        let mut d = DialogModel::new("Title", 400, false);
        d.set_sentence("Save changes to this file?");
        d.add_button("Save", 1, true, false, "");
        d.add_button("Cancel", 0, false, true, "");
        let l = d.layout(&host, None);
        // width: the sentence's longest word + padding fits in 400
        assert_eq!(l.width, 400);
        // title row 44 + 1 + 20, a 20 px sentence + 16, parts none + 8, buttons 28, bottom 20
        assert_eq!(l.height, 44 + 1 + 20 + 20 + 16 + 8 + 28 + 20);
        let text = l.text_area.unwrap();
        assert_eq!((text.x, text.y, text.w, text.h), (24, 65, 352, 20));
        // the buttons sit at the bottom right, Cancel then Save
        assert_eq!(l.buttons.len(), 2);
        let save = &l.buttons[1];
        assert_eq!(save.index, 0);
        assert_eq!(save.bounds.y + save.bounds.h, l.height - 20);
        assert_eq!(save.bounds.x + save.bounds.w, l.width - 24);
        assert!(l.buttons[0].bounds.x < save.bounds.x);
        // at full height nothing scrolls
        assert!(!l.scroll.scrolls());
        // a short window scrolls the parts above the buttons
        let short = d.layout(&host, Some(202));
        assert_eq!(short.height, 152);
        assert!(short.scroll.scrolls());
        assert_eq!(short.scroll.top, 45);
        assert!(short.scroll.top + short.scroll.height <= 152 - 48);
        // a tiny parent is not clamped below its parts
        assert_eq!(d.layout(&host, Some(100)).height, d.layout(&host, None).height);
        // fields take the sentence's width, contents keep theirs; a labelled part adds a label row
        let mut f = DialogModel::new("Field", 400, false);
        f.parts.push(DialogPart { kind: PartKind::Field { label: "Name".into() }, width: 10, height: 26 });
        f.parts.push(DialogPart { kind: PartKind::Content { name: "Picker".into() }, width: 100, height: 40 });
        let l = f.layout(&host, None);
        assert_eq!(l.width, 400);
        assert_eq!(l.text_area, None);
        // 45 + 20, label 18 + field 36, label 18 + content 50, parts 10, buttons none, bottom 20
        assert_eq!(l.height, 45 + 20 + 18 + 36 + 18 + 50 + 10 + 20);
        // an icon makes the sentence area at least the sign's height
        let mut i = DialogModel::new("Icon", 400, true);
        i.set_sentence("Hi");
        assert_eq!(i.layout(&host, None).text_area.unwrap().h, 32);
        // a long word widens the window, but not past 720
        let mut w = DialogModel::new("Wide", 400, false);
        w.set_sentence(&"x".repeat(200));
        assert_eq!(w.layout(&host, None).width, 720);
    }

    #[test]
    fn the_window_construction_places_parts_buttons_and_the_sign() {
        // sentence runs: {0} names the accent, |bars| alternate
        assert_eq!(
            sentence_runs("Save changes to {0}?", "song.flp"),
            [
                SentenceRun { text: "Save changes to ".into(), accent: false },
                SentenceRun { text: "song.flp".into(), accent: true },
                SentenceRun { text: "?".into(), accent: false },
            ]
        );
        assert_eq!(
            sentence_runs("This will |delete| 2 tracks and |all| of them.", ""),
            [
                SentenceRun { text: "This will ".into(), accent: false },
                SentenceRun { text: "delete".into(), accent: true },
                SentenceRun { text: " 2 tracks and ".into(), accent: false },
                SentenceRun { text: "all".into(), accent: true },
                SentenceRun { text: " of them.".into(), accent: false },
            ]
        );
        assert_eq!(sentence_runs("", "x"), Vec::<SentenceRun>::new());
        // a full window: title row, body, sign, placed parts, one accent button
        let mut host = Measure;
        let mut d = DialogModel::new("Delete?", 400, true);
        d.set_icon(DialogIcon::Warning);
        d.set_sentence("Delete {0}?");
        d.parts.push(DialogPart { kind: PartKind::Field { label: "Name".into() }, width: 200, height: 26 });
        d.parts.push(DialogPart { kind: PartKind::Content { name: String::new() }, width: 100, height: 40 });
        d.add_button("Delete", 1, true, false, "");
        d.add_button("Cancel", 0, false, true, "");
        let (spec, mut runtime) = open_dialog(&mut host, &d, DialogKind::Overlay, "a.flp", None, 0);
        assert_eq!(spec.title, "Delete?");
        assert_eq!(spec.title_row, Rect { x: 0, y: 3, w: spec.width, h: 41 });
        assert_eq!(spec.body.y, 45);
        assert!(spec.frame.rounded && spec.frame.shadow && spec.frame.accent_strip && spec.keep_above_main_window);
        let sign = spec.sign.unwrap();
        assert_eq!((sign.bounds.w, sign.bounds.h), (32, 32));
        assert_eq!(sign.glyph, "!");
        assert_eq!(sign.tone, DialogIcon::Warning);
        assert_eq!(spec.sentence[1], SentenceRun { text: "a.flp".into(), accent: true });
        assert_eq!(spec.parts.len(), 2);
        let field = &spec.parts[0];
        assert_eq!(field.bounds.h, 26);
        assert_eq!(field.label.as_ref().unwrap().1, "Name");
        assert_eq!(field.label.as_ref().unwrap().0.h, 18);
        assert!(field.label.as_ref().unwrap().0.y < field.bounds.y);
        let content = &spec.parts[1];
        assert_eq!(content.bounds.w, 100);
        assert_eq!(content.bounds.x, 24 + (spec.width - 48 - 100) / 2); // centred in the body
        assert_eq!(content.label, None);
        assert_eq!(spec.buttons.len(), 2);
        let accent: Vec<_> = spec.buttons.iter().filter(|b| b.accent).collect();
        assert_eq!(accent.len(), 1);
        assert_eq!(accent[0].text, "Delete");
        assert_eq!(accent[0].result, 1);
        assert!(accent[0].letter_index >= 0);
        let cancel = spec.buttons.iter().find(|b| b.cancels).unwrap();
        assert!(!cancel.accent);
        // the runtime starts opening on the primary button, then shows modal
        assert_eq!(runtime.state, ModalState::Opening);
        assert_eq!(runtime.focused, 0);
        assert_eq!(runtime.stack_depth, 1);
        assert!(!runtime.blocks_input());
        runtime.shown();
        assert_eq!(runtime.state, ModalState::Modal);
        assert!(runtime.blocks_input());
        // a window kind is square with no dim; no icon, no sign
        let mut plain = DialogModel::new("Plain", 400, false);
        plain.set_sentence("Hi");
        let (spec, _) = open_dialog(&mut host, &plain, DialogKind::Window, "", None, 2);
        assert!(!spec.frame.rounded && !spec.frame.dim && spec.frame.top_level);
        assert_eq!(spec.sign, None);
    }

    #[test]
    fn the_modal_state_machine_presses_escape_and_closes() {
        let mut d = DialogModel::new("Save?", 400, false);
        d.add_button("Save", 1, true, false, "");
        d.add_button("Cancel", 0, false, true, "");
        let mut r = DialogRuntime::new(2);
        assert_eq!(r.state, ModalState::Modal);
        assert_eq!(r.stack_depth, 3);
        assert!(r.blocks_input());
        assert_eq!(r.focused, 0);
        // Return presses the primary (Save, added first here)
        assert_eq!(r.key(&d, DialogKey::Return, &[true, true]), DialogKeyOutcome::Pressed(0));
        assert_eq!(r.focused, 0);
        // a disabled primary does nothing
        assert_eq!(r.key(&d, DialogKey::Return, &[false, true]), DialogKeyOutcome::Ignored);
        // Escape presses Cancel
        assert_eq!(r.key(&d, DialogKey::Escape, &[true, true]), DialogKeyOutcome::Pressed(1));
        assert_eq!(r.focused, 1);
        // a letter
        assert_eq!(r.key(&d, DialogKey::Char('s'), &[true, true]), DialogKeyOutcome::Pressed(0));
        // no cancel: Escape closes with 0
        let mut n = DialogModel::new("Notice", 400, false);
        n.add_button("OK", 1, false, false, "");
        let mut r = DialogRuntime::new(0);
        assert_eq!(r.key(&n, DialogKey::Escape, &[true]), DialogKeyOutcome::Dismissed(0));
        assert_eq!(r.state, ModalState::Closing);
        assert_eq!(r.result, Some(0));
        assert!(!r.blocks_input());
        r.finish_close();
        assert_eq!(r.state, ModalState::Closed);
        assert_eq!(r.stack_depth, 0);
        // nothing after closing
        assert_eq!(r.key(&n, DialogKey::Return, &[true]), DialogKeyOutcome::Ignored);
        // an explicit exit
        let mut r = DialogRuntime::new(0);
        r.exit(1);
        assert_eq!(r.result, Some(1));
        r.exit(2); // already closing: the first result stays
        assert_eq!(r.result, Some(1));
        // the opening state only becomes modal when shown
        let mut r = DialogRuntime { state: ModalState::Opening, ..DialogRuntime::new(0) };
        assert!(!r.blocks_input());
        r.shown();
        assert_eq!(r.state, ModalState::Modal);
    }

    // Dialogs.cpp FlMessageWindow
    #[test]
    fn fl_messages_size_their_rows_and_place_their_buttons() {
        assert_eq!(fl_message_row_width(false), 380);
        assert_eq!(fl_message_row_width(true), 426);
        assert_eq!(fl_message_buttons(0), FlMessageButtons::Row { return_index: None, escape_index: None });
        assert_eq!(fl_message_buttons(1), FlMessageButtons::Row { return_index: Some(0), escape_index: None });
        assert_eq!(fl_message_buttons(2), FlMessageButtons::Row { return_index: Some(0), escape_index: Some(1) });
        assert_eq!(fl_message_buttons(3), FlMessageButtons::Stacked);
        assert_eq!(fl_message_buttons(5), FlMessageButtons::Stacked);
    }

    // Dialogs.cpp FlMessageWindow (the exclusive choices)
    #[test]
    fn fl_message_options_start_clamped_and_answer_the_first_tick() {
        assert_eq!(fl_message_option(-1, 3), Some(0));
        assert_eq!(fl_message_option(1, 3), Some(1));
        assert_eq!(fl_message_option(9, 3), Some(2));
        assert_eq!(fl_message_option(0, 0), None);
        assert_eq!(fl_message_chosen_option(&[false, true, false]), 1);
        assert_eq!(fl_message_chosen_option(&[false, false]), 0);
        assert_eq!(fl_message_chosen_option(&[]), 0);
    }

    #[test]
    fn the_frame_decisions_follow_the_kind() {
        let window = frame_decisions(DialogKind::Window);
        assert!(!window.rounded && !window.shadow && !window.dim && window.accent_strip && !window.accent_outline && window.top_level);
        let overlay = frame_decisions(DialogKind::Overlay);
        assert!(overlay.rounded && overlay.shadow && overlay.dim && overlay.accent_strip && !overlay.top_level);
        let coach = frame_decisions(DialogKind::Coach);
        assert!(coach.rounded && coach.shadow && coach.dim && !coach.accent_strip && coach.accent_outline && !coach.top_level);
    }
}

//! The form of a script's ScriptDialog panel: the controls the script asks for, Preview (automatic, when a
//! control changes), Regenerate, Reset, Edit script and Accept. Port of the pure logic of `src/ui/ScriptPanel.h`;
//! the JUCE controls, the text layout that measures the description and the tool window are host glue (the host
//! passes the measured heights and text widths in, and runs a preview form when [`ScriptPanel::tick`] hands one
//! back). The form types mirror `core/ScriptDialog.h` (`scriptform`); `lynx-core` does not carry them, so they
//! live here with the panel, as `versions_panel` keeps its model.
//!
//! The rules, in FL's: a value / knob is a slider (a knobInt snaps to whole steps and shows no decimals), a combo
//! holds the option index, a checkbox is 1 or 0, text is text, and a Control Surface preset is only a note
//! (not available in LYNX SHARE). With Preview ticked a change previews once the drag pauses (250 ms); Regenerate
//! and the first preview (when Preview starts ticked) go on the next tick. Reset puts the defaults back and
//! previews. Accept hands the form back and is not a dismissal; closing any other way is, once.

use crate::dialog_frame::{body_of, title_row, TITLE_ROW_HEIGHT};
use crate::window_places::Rect;

/// The description is laid out at this width (500 - 2 * 12 - 8: the panel, its padding and the frame's gap).
pub const DESCRIPTION_WIDTH: i32 = 500 - 2 * 12 - 8;
/// The body padding (`theme::space::lg`).
pub const BODY_PAD: i32 = 12;
/// What a surface control shows.
pub const SURFACE_NOTE: &str = "(Control Surface presets are not available in LYNX SHARE)";
/// A slider's text box in the C++ (`setTextBoxStyle (TextBoxRight, false, 84, 22)`).
pub const SLIDER_TEXT_BOX_W: i32 = 84;
pub const SLIDER_TEXT_BOX_H: i32 = 22;
/// The height of one control's row, plus the gap under it (`28 + 8` in `resized`, `36` a control in the height).
pub const CONTROL_ROW_H: i32 = 28;
pub const CONTROL_GAP: i32 = 8;
/// The title row's growth over the old 26 px header line and its 8 px gap (round 190oo WG-6).
pub const TITLE_GROWTH: i32 = TITLE_ROW_HEIGHT + 1 - 26 - 8;
/// The measured description height the C++ member starts from (only used when there is a description).
pub const DESCRIPTION_HEIGHT_DEFAULT: i32 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ControlType {
    /// AddInput: a number.
    #[default]
    Value,
    /// AddInputKnob: a float in min..max.
    Knob,
    /// AddInputKnobInt.
    KnobInt,
    /// AddInputCombo: the option's index.
    Combo,
    /// AddInputCheckbox.
    Checkbox,
    /// AddInputText.
    Text,
    /// AddInputSurface: shown as a note.
    Surface,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Control {
    pub control_type: ControlType,
    /// "Group: Label" inside a group.
    pub name: String,
    pub hint: String,
    pub value: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub options: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Form {
    pub title: String,
    pub description: String,
    pub controls: Vec<Control>,
}

/// What differs between the hosts: the accept button's text (Edison: "Run", the Piano roll: "Accept"), whether
/// Preview starts ticked, and whether the host can preview / edit / be told about a dismissal.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub accept_text: String,
    pub preview_on: bool,
    pub has_preview: bool,
    pub has_edit: bool,
    pub has_dismissed: bool,
}

/// One control's editor, as the C++ builds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Editor {
    /// A slider: the range is `min(maximum, minimum) ..= ` the larger end, widened by 1 when both ends are
    /// equal; a knobInt steps by 1 and shows no decimals, the others step freely and show 3.
    Slider { min: f64, max: f64, step: f64, decimals: u32, value: f64 },
    /// A combo box: the selected option index, or -1 when the form's value names none.
    Combo { options: Vec<String>, selected: i32 },
    Checkbox { on: bool },
    Text { text: String },
    /// A note, not an editor.
    Surface,
}

fn slider_editor(c: &Control) -> Editor {
    let lo = c.minimum.min(c.maximum);
    let hi = c.maximum.max(c.minimum);
    let int_step = c.control_type == ControlType::KnobInt;
    let (max, step, decimals) = (if hi > lo { hi } else { lo + 1.0 }, if int_step { 1.0 } else { 0.0 }, if int_step { 0 } else { 3 });
    // (JUCE's setValue snaps to the step, dontSendNotification: the form keeps its value until the slider moves)
    let value = snap(step, lo, c.value.clamp(lo, max)).clamp(lo, max);
    Editor::Slider { min: lo, max, step, decimals, value }
}

fn snap(step: f64, min: f64, value: f64) -> f64 {
    if step > 0.0 {
        min + ((value - min) / step).round() * step
    } else {
        value
    }
}

/// The combo's selected index for a form value: `(int) value` truncated, or -1 outside the options.
fn combo_selected(c: &Control) -> i32 {
    let i = c.value as i32;
    if i >= 0 && (i as usize) < c.options.len() {
        i
    } else {
        -1
    }
}

fn editor_for(c: &Control) -> Editor {
    use ControlType::*;
    match c.control_type {
        Value | Knob | KnobInt => slider_editor(c),
        Combo => Editor::Combo { options: c.options.clone(), selected: combo_selected(c) },
        Checkbox => Editor::Checkbox { on: c.value != 0.0 },
        Text => Editor::Text { text: c.text.clone() },
        Surface => Editor::Surface,
    }
}

/// The description's height from its laid-out height: `jlimit (22, 200, ceil (height) + 6)`.
pub fn description_height_for(layout_height_px: f64) -> i32 {
    (layout_height_px.ceil() as i32 + 6).clamp(22, 200)
}

/// The six button widths: the minimums the English texts take, widened to their text (plus padding), at most
/// 120 px wider each. `measure` is the width of the shown button text in the body font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonWidths {
    pub preview: i32,
    pub regenerate: i32,
    pub cancel: i32,
    pub run: i32,
    pub edit: i32,
    pub reset: i32,
    /// How much wider than the English minimums the panel must grow (at most 260).
    pub extra: i32,
}

impl ButtonWidths {
    pub const MIN_PREVIEW: i32 = 84;
    pub const MIN_REGENERATE: i32 = 92;
    pub const MIN_CANCEL: i32 = 70;
    pub const MIN_RUN: i32 = 70;
    pub const MIN_EDIT: i32 = 82;
    pub const MIN_RESET: i32 = 64;

    fn widen(min_width: i32, padding: i32, text_width: f64) -> i32 {
        (text_width.ceil() as i32 + padding).clamp(min_width, min_width + 120)
    }
}

/// The bounds `resized` gives the parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub header: Rect,
    pub description: Option<Rect>,
    /// (label, editor) per control.
    pub rows: Vec<(Rect, Rect)>,
    pub preview: Rect,
    pub regenerate: Rect,
    pub run: Rect,
    pub cancel: Rect,
    pub edit: Rect,
    pub reset: Rect,
}

/// The panel: a form, its defaults and its editors, with Preview's pending tick and the accept / dismissal state.
#[derive(Clone, Debug)]
pub struct ScriptPanel {
    form: Form,
    defaults: Form,
    editors: Vec<Editor>,
    accept_text: String,
    has_preview: bool,
    has_edit: bool,
    has_dismissed: bool,
    preview_toggle: bool,
    preview_due_ms: Option<i64>,
    accepted: bool,
    closed: bool,
    dismissed_fired: bool,
    description_height: i32,
}

impl ScriptPanel {
    /// `now_ms` is the host's clock; `description_layout_height` is the laid-out height of the description
    /// text at [`DESCRIPTION_WIDTH`] (ignored when the description is empty).
    pub fn new(form: Form, options: Options, description_layout_height: f64, now_ms: i64) -> Self {
        let editors = form.controls.iter().map(editor_for).collect();
        let description_height = if form.description.is_empty() {
            DESCRIPTION_HEIGHT_DEFAULT
        } else {
            description_height_for(description_layout_height)
        };
        let mut panel = Self {
            form: form.clone(),
            defaults: form,
            editors,
            accept_text: if options.accept_text.is_empty() { "Run".to_owned() } else { options.accept_text },
            has_preview: options.has_preview,
            has_edit: options.has_edit,
            has_dismissed: options.has_dismissed,
            preview_toggle: false,
            preview_due_ms: None,
            accepted: false,
            closed: false,
            dismissed_fired: false,
            description_height,
        };
        if options.has_preview && options.preview_on {
            panel.preview_toggle = true;
            panel.preview_due_ms = Some(now_ms + 1); // (the first preview: the script with its starting values)
        }
        panel
    }

    pub fn form(&self) -> &Form {
        &self.form
    }

    pub fn editors(&self) -> &[Editor] {
        &self.editors
    }

    pub fn editor(&self, i: usize) -> Option<&Editor> {
        self.editors.get(i)
    }

    /// The accept button's text: the host's, or "Run".
    pub fn accept_text(&self) -> &str {
        &self.accept_text
    }

    pub fn preview_visible(&self) -> bool {
        self.has_preview
    }

    pub fn regenerate_visible(&self) -> bool {
        self.has_preview
    }

    pub fn edit_visible(&self) -> bool {
        self.has_edit
    }

    pub fn preview_toggle(&self) -> bool {
        self.preview_toggle
    }

    /// When the pending preview fires, if any.
    pub fn preview_due_ms(&self) -> Option<i64> {
        self.preview_due_ms
    }

    pub fn accepted(&self) -> bool {
        self.accepted
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The description's height (the default when there is no description: it is not laid out then).
    pub fn description_height(&self) -> i32 {
        self.description_height
    }

    fn changed(&mut self, now_ms: i64) {
        if self.preview_toggle {
            self.preview_due_ms = Some(now_ms + 250); // (a drag previews once it pauses)
        }
    }

    /// The Preview tick box: ticking previews on the next tick, unticking stops the timer.
    pub fn set_preview_toggle(&mut self, on: bool, now_ms: i64) {
        self.preview_toggle = on;
        self.preview_due_ms = if on { Some(now_ms + 1) } else { None };
    }

    /// Regenerate: a preview on the next tick, ticked or not.
    pub fn regenerate(&mut self, now_ms: i64) {
        self.preview_due_ms = Some(now_ms + 1);
    }

    /// The timer: the preview once its time comes (the timer stops either way), as the form to preview with.
    pub fn tick(&mut self, now_ms: i64) -> Option<Form> {
        let due = self.preview_due_ms?;
        if now_ms < due {
            return None;
        }
        self.preview_due_ms = None;
        self.has_preview.then(|| self.form.clone())
    }

    /// A slider moved: snapped to its step and clamped to its range, written back to the form. A move to the
    /// value already shown changes nothing (JUCE fires no value change).
    pub fn set_slider(&mut self, i: usize, value: f64, now_ms: i64) {
        let Editor::Slider { min, max, step, value: shown, .. } = &mut self.editors[i] else { return };
        let v = snap(*step, *min, value).clamp(*min, *max);
        if v == *shown {
            return;
        }
        *shown = v;
        self.form.controls[i].value = v;
        self.changed(now_ms);
    }

    /// A combo picked: the form takes the index (never below 0). Picking the shown one changes nothing.
    pub fn set_combo(&mut self, i: usize, index: i32, now_ms: i64) {
        let Editor::Combo { options, selected } = &mut self.editors[i] else { return };
        let picked = if index >= 0 && (index as usize) < options.len() { index } else { -1 };
        if picked == *selected {
            return;
        }
        *selected = picked;
        self.form.controls[i].value = f64::from(picked.max(0));
        self.changed(now_ms);
    }

    /// A checkbox clicked: the form takes 1 or 0.
    pub fn set_checkbox(&mut self, i: usize, on: bool, now_ms: i64) {
        let Editor::Checkbox { on: shown } = &mut self.editors[i] else { return };
        if on == *shown {
            return;
        }
        *shown = on;
        self.form.controls[i].value = if on { 1.0 } else { 0.0 };
        self.changed(now_ms);
    }

    /// A text editor edited.
    pub fn set_text(&mut self, i: usize, text: &str, now_ms: i64) {
        let Editor::Text { text: shown } = &mut self.editors[i] else { return };
        if text == shown.as_str() {
            return;
        }
        *shown = text.to_owned();
        self.form.controls[i].text = text.to_owned();
        self.changed(now_ms);
    }

    /// Reset: the defaults back into the form and every editor, then a change (a preview if Preview is ticked).
    pub fn reset(&mut self, now_ms: i64) {
        self.form = self.defaults.clone();
        for (i, c) in self.defaults.controls.iter().enumerate() {
            self.editors[i] = editor_for(c);
        }
        self.changed(now_ms);
    }

    /// Accept (the run button): the pending preview stops, the panel is not dismissed, and the form goes back.
    pub fn accept(&mut self) -> Form {
        self.preview_due_ms = None;
        self.accepted = true;
        self.closed = true;
        self.form.clone()
    }

    /// Close without accepting (Cancel, or the window going away): the dismissal fires once, if there is one;
    /// after an accept it never does. Returns whether it fired.
    pub fn close(&mut self) -> bool {
        self.preview_due_ms = None;
        self.closed = true;
        if !self.accepted && self.has_dismissed && !self.dismissed_fired {
            self.dismissed_fired = true;
            return true;
        }
        false
    }

    /// The button widths from the shown texts' measured widths (round 190oo WG-13: translated buttons) — the
    /// hidden ones (no preview, no edit) keep their minimums and do not count.
    pub fn button_widths(&self, measure: impl Fn(&str) -> f64) -> ButtonWidths {
        let before = (self.has_preview.then_some(ButtonWidths::MIN_PREVIEW + ButtonWidths::MIN_REGENERATE).unwrap_or(0))
            + ButtonWidths::MIN_CANCEL
            + ButtonWidths::MIN_RUN
            + (self.has_edit.then_some(ButtonWidths::MIN_EDIT).unwrap_or(0))
            + ButtonWidths::MIN_RESET;
        let preview = ButtonWidths::widen(ButtonWidths::MIN_PREVIEW, 30, measure("Preview"));
        let regenerate = ButtonWidths::widen(ButtonWidths::MIN_REGENERATE, 18, measure("Regenerate"));
        let cancel = ButtonWidths::widen(ButtonWidths::MIN_CANCEL, 18, measure("Cancel"));
        let run = ButtonWidths::widen(ButtonWidths::MIN_RUN, 18, measure(&self.accept_text.clone()));
        let edit = ButtonWidths::widen(ButtonWidths::MIN_EDIT, 18, measure("Edit script"));
        let reset = ButtonWidths::widen(ButtonWidths::MIN_RESET, 18, measure("Reset"));
        let after = (self.has_preview.then_some(preview + regenerate).unwrap_or(0))
            + cancel
            + run
            + (self.has_edit.then_some(edit).unwrap_or(0))
            + reset;
        ButtonWidths { preview, regenerate, cancel, run, edit, reset, extra: (after - before).min(260) }
    }

    /// The panel's size: `500 + buttonWidths().extra` wide, and the height of its parts.
    pub fn panel_size(&self, widths: ButtonWidths) -> (i32, i32) {
        let description = if self.form.description.is_empty() { 0 } else { self.description_height + 8 };
        let height = 24 + 34 + TITLE_GROWTH + description + self.form.controls.len() as i32 * (CONTROL_ROW_H + CONTROL_GAP) + 52;
        (500 + widths.extra, height)
    }

    /// `resized`: the title row, the description, one row per control (label 150 wide at the left), and the
    /// button row (preview and regenerate at the left, the rest at the right in run-buttons-first order).
    pub fn layout(&self, bounds: Rect, widths: ButtonWidths) -> Layout {
        let header = title_row(bounds);
        let mut area = reduced(body_of(bounds), BODY_PAD);
        let description = if self.form.description.is_empty() {
            None
        } else {
            let d = take_top(&mut area, self.description_height);
            take_top(&mut area, 8);
            Some(d)
        };
        let mut rows = Vec::with_capacity(self.editors.len());
        for _ in &self.editors {
            let mut row = take_top(&mut area, CONTROL_ROW_H);
            let label = take_left(&mut row, 150);
            rows.push((label, row));
            take_top(&mut area, CONTROL_GAP);
        }
        let mut buttons = take_bottom(&mut area, 30);
        let preview = take_left(&mut buttons, widths.preview);
        let regenerate = take_left(&mut buttons, widths.regenerate);
        let run = take_right(&mut buttons, widths.run);
        take_right(&mut buttons, 6);
        let cancel = take_right(&mut buttons, widths.cancel);
        take_right(&mut buttons, 6);
        let edit = take_right(&mut buttons, widths.edit);
        take_right(&mut buttons, 6);
        let reset = take_right(&mut buttons, widths.reset);
        Layout { header, description, rows, preview, regenerate, run, cancel, edit, reset }
    }
}

fn reduced(r: Rect, by: i32) -> Rect {
    Rect::new(r.x + by, r.y + by, (r.w - 2 * by).max(0), (r.h - 2 * by).max(0))
}

fn take_top(area: &mut Rect, amount: i32) -> Rect {
    let h = amount.min(area.h).max(0);
    let out = Rect::new(area.x, area.y, area.w, h);
    area.y += h;
    area.h -= h;
    out
}

fn take_bottom(area: &mut Rect, amount: i32) -> Rect {
    let h = amount.min(area.h).max(0);
    area.h -= h;
    Rect::new(area.x, area.y + area.h, area.w, h)
}

fn take_left(area: &mut Rect, amount: i32) -> Rect {
    let w = amount.min(area.w).max(0);
    let out = Rect::new(area.x, area.y, w, area.h);
    area.x += w;
    area.w -= w;
    out
}

fn take_right(area: &mut Rect, amount: i32) -> Rect {
    let w = amount.min(area.w).max(0);
    area.w -= w;
    Rect::new(area.x + area.w, area.y, w, area.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(t: ControlType, value: f64) -> Control {
        Control { control_type: t, value, ..Control::default() }
    }

    fn knob_int(value: f64, lo: f64, hi: f64) -> Control {
        Control { control_type: ControlType::KnobInt, value, minimum: lo, maximum: hi, ..Control::default() }
    }

    fn combo(value: f64, options: &[&str]) -> Control {
        Control { control_type: ControlType::Combo, value, options: options.iter().map(|s| s.to_string()).collect(), ..Control::default() }
    }

    fn shown_width(text: &str) -> f64 {
        // 7 px a character: the C++ measure of the shown button text stands in for the host's font.
        text.chars().count() as f64 * 7.0
    }

    #[test]
    fn editors_follow_the_control_types() {
        let mut form = Form { title: "T".into(), description: "D".into(), ..Form::default() };
        form.controls = vec![
            // a value slider: reversed ends are put in order, 3 decimals, free step
            Control { control_type: ControlType::Value, value: 0.25, minimum: 1.0, maximum: 0.0, ..Control::default() },
            // a knobInt: step 1, no decimals (the slider snaps its starting value, the form keeps 3.6)
            knob_int(3.6, 0.0, 10.0),
            // equal ends: the range widens by 1
            knob_int(5.0, 5.0, 5.0),
            // a combo value past the options selects nothing, the form value is untouched until picked
            combo(9.0, &["a", "b"]),
            combo(1.9, &["a", "b"]), // (int) truncates
            Control { control_type: ControlType::Checkbox, value: 0.0, ..Control::default() },
            Control { control_type: ControlType::Checkbox, value: -2.5, ..Control::default() },
            Control { control_type: ControlType::Text, text: "hi".into(), ..Control::default() },
            Control { control_type: ControlType::Surface, ..Control::default() },
        ];
        let p = ScriptPanel::new(form, Options::default(), 40.0, 0);
        assert_eq!(p.editor(0), Some(&Editor::Slider { min: 0.0, max: 1.0, step: 0.0, decimals: 3, value: 0.25 }));
        assert_eq!(p.editor(1), Some(&Editor::Slider { min: 0.0, max: 10.0, step: 1.0, decimals: 0, value: 4.0 }));
        assert_eq!(p.form().controls[1].value, 3.6);
        assert_eq!(p.editor(2), Some(&Editor::Slider { min: 5.0, max: 6.0, step: 1.0, decimals: 0, value: 5.0 }));
        assert_eq!(p.editor(3), Some(&Editor::Combo { options: vec!["a".into(), "b".into()], selected: -1 }));
        assert_eq!(p.form().controls[3].value, 9.0);
        assert_eq!(p.editor(4), Some(&Editor::Combo { options: vec!["a".into(), "b".into()], selected: 1 }));
        assert_eq!(p.editor(5), Some(&Editor::Checkbox { on: false }));
        assert_eq!(p.editor(6), Some(&Editor::Checkbox { on: true }));
        assert_eq!(p.editor(7), Some(&Editor::Text { text: "hi".into() }));
        assert_eq!(p.editor(8), Some(&Editor::Surface));
        // the description height: ceil + 6, clamped to 22..200
        assert_eq!(p.description_height(), 46);
        assert_eq!(description_height_for(0.0), 22);
        assert_eq!(description_height_for(1000.0), 200);
        assert_eq!(description_height_for(16.1), 23);
    }

    #[test]
    fn edits_write_back_and_preview_after_the_pause() {
        let options = Options { preview_on: true, has_preview: true, ..Options::default() };
        let form = Form {
            controls: vec![knob_int(1.0, 0.0, 10.0), combo(0.0, &["x", "y"]), control(ControlType::Checkbox, 0.0)],
            ..Form::default()
        };
        let mut p = ScriptPanel::new(form, options, 0.0, 100);
        // Preview starts ticked: the first preview is due on the next tick
        assert_eq!(p.preview_due_ms(), Some(101));
        assert!(p.tick(100).is_none());
        let first = p.tick(101).expect("the starting preview");
        assert_eq!(first.controls[0].value, 1.0);
        assert_eq!(p.preview_due_ms(), None);

        // a knobInt drag snaps to whole steps and clamps; the preview waits for the pause (250 ms)
        p.set_slider(0, 4.6, 200);
        assert_eq!(p.form().controls[0].value, 5.0);
        assert_eq!(p.preview_due_ms(), Some(450));
        p.set_slider(0, 99.0, 300); // still dragging: the due time moves on
        assert_eq!(p.form().controls[0].value, 10.0);
        assert_eq!(p.preview_due_ms(), Some(550));
        p.set_slider(0, 10.0, 400); // the value already shown: no change, no new due time
        assert_eq!(p.preview_due_ms(), Some(550));
        assert!(p.tick(549).is_none());
        assert_eq!(p.tick(550).expect("the paused preview").controls[0].value, 10.0);

        // unticking stops the timer: edits no longer schedule a preview
        p.set_preview_toggle(false, 600);
        p.set_combo(1, 1, 700);
        assert_eq!(p.form().controls[1].value, 1.0);
        assert_eq!(p.preview_due_ms(), None);
        p.set_checkbox(2, true, 800);
        assert_eq!(p.form().controls[2].value, 1.0);

        // regenerate previews on the next tick even unticked; ticking resumes the 1 ms preview and the pause previews
        p.regenerate(900);
        assert_eq!(p.tick(901).expect("regenerate").controls.len(), 3);
        p.set_preview_toggle(true, 1000);
        assert_eq!(p.preview_due_ms(), Some(1001));
        assert!(p.tick(1001).is_some());
    }

    #[test]
    fn reset_restores_the_defaults_and_accept_is_not_a_dismissal() {
        let options = Options { has_preview: true, preview_on: true, has_dismissed: true, ..Options::default() };
        let form = Form {
            controls: vec![control(ControlType::Value, 0.5), combo(1.0, &["a", "b"])],
            ..Form::default()
        };
        let mut p = ScriptPanel::new(form, options, 0.0, 0);
        assert!(p.tick(1).is_some());
        p.set_slider(0, 0.9, 10);
        p.set_combo(1, 0, 20);
        p.reset(30);
        assert_eq!(p.form().controls[0].value, 0.5);
        assert_eq!(p.editor(0), Some(&Editor::Slider { min: 0.0, max: 1.0, step: 0.0, decimals: 3, value: 0.5 }));
        assert_eq!(p.editor(1), Some(&Editor::Combo { options: vec!["a".into(), "b".into()], selected: 1 }));
        assert_eq!(p.preview_due_ms(), Some(280)); // (reset is a change: Preview is ticked)

        let accepted = p.accept();
        assert_eq!(accepted.controls[1].value, 1.0);
        assert!(p.accepted() && p.preview_due_ms().is_none());
        assert!(!p.close()); // (accepted: never dismissed)

        // closing without accepting dismisses once
        let mut q = ScriptPanel::new(Form::default(), Options { has_dismissed: true, ..Options::default() }, 0.0, 0);
        assert!(q.close());
        assert!(!q.close());
        // and with no dismissal callback there is nothing to fire
        let mut r = ScriptPanel::new(Form::default(), Options::default(), 0.0, 0);
        assert!(!r.close());
    }

    #[test]
    fn button_widths_widen_to_the_text_and_grow_the_panel() {
        let options = Options { has_preview: true, has_edit: true, has_dismissed: true, ..Options::default() };
        let form = Form { description: "words".into(), controls: vec![control(ControlType::Value, 0.0); 2], ..Form::default() };
        let p = ScriptPanel::new(form, options, 40.0, 0);
        let w = p.button_widths(shown_width);
        // each width: ceil (text) + padding (30 for the tick box, 18 for the buttons), at least its minimum
        assert_eq!(w.preview, ButtonWidths::MIN_PREVIEW); // "Preview" (49 + 30) is under its minimum
        assert_eq!(w.regenerate, ButtonWidths::MIN_REGENERATE); // "Regenerate" (70 + 18) is under its minimum too
        assert_eq!(w.cancel, ButtonWidths::MIN_CANCEL); // "Cancel" is narrower than the minimum
        assert_eq!(w.run, ButtonWidths::MIN_RUN); // "Run" (the default accept text)
        assert_eq!(w.edit, (11.0f64 * 7.0).ceil() as i32 + 18); // "Edit script"
        assert_eq!(w.reset, ButtonWidths::MIN_RESET);
        let before = 84 + 92 + 70 + 70 + 82 + 64;
        let after = w.preview + w.regenerate + w.cancel + w.run + w.edit + w.reset;
        assert_eq!(w.extra, (after - before).min(260));
        // the panel: 500 + extra wide; 24 + 34 + title growth + description (46 + 8) + 2 controls + 52 high
        assert_eq!(p.panel_size(w), (500 + w.extra, 24 + 34 + TITLE_GROWTH + 54 + 2 * 36 + 52));

        // a very long translation: each button at most 120 over its minimum, the growth capped at 260
        let long = p.button_widths(|_| 1000.0);
        assert_eq!(long.preview, ButtonWidths::MIN_PREVIEW + 120);
        assert_eq!(long.extra, 260);

        // without preview / edit the hidden buttons do not count, and the host's accept word is used
        let options = Options { accept_text: "Akzeptieren".into(), ..Options::default() };
        let p = ScriptPanel::new(Form::default(), options, 0.0, 0);
        assert!(!p.preview_visible() && !p.regenerate_visible() && !p.edit_visible());
        let w = p.button_widths(shown_width);
        assert_eq!(p.accept_text(), "Akzeptieren");
        assert_eq!(w.run, (11.0f64 * 7.0).ceil() as i32 + 18);
        assert_eq!(w.extra, w.cancel + w.run + w.reset - (70 + 70 + 64));
        // no description and no controls: the height is the frame alone (the description height stays default)
        assert_eq!(p.description_height(), DESCRIPTION_HEIGHT_DEFAULT);
        assert_eq!(p.panel_size(w).1, 24 + 34 + TITLE_GROWTH + 52);
    }

    #[test]
    fn the_layout_gives_every_part_its_bounds() {
        let options = Options { has_preview: true, has_edit: true, ..Options::default() };
        let form = Form {
            description: "words".into(),
            controls: vec![combo(0.0, &["x"]), control(ControlType::Checkbox, 1.0)],
            ..Form::default()
        };
        let p = ScriptPanel::new(form, options, 40.0, 0);
        let w = ButtonWidths { preview: 60, regenerate: 70, cancel: 60, run: 60, edit: 70, reset: 60, extra: 0 };
        let (pw, ph) = p.panel_size(w);
        let l = p.layout(Rect::new(0, 0, pw, ph), w);
        assert_eq!(l.header, title_row(Rect::new(0, 0, pw, ph)));
        // body reduced by 12: the description (46 high) then an 8 px gap, then 28 + 8, then 28 + 8
        let body = reduced(body_of(Rect::new(0, 0, pw, ph)), BODY_PAD);
        assert_eq!(l.description, Some(Rect::new(body.x, body.y, body.w, 46)));
        let row0_y = body.y + 46 + 8;
        assert_eq!(l.rows[0], (Rect::new(body.x, row0_y, 150, 28), Rect::new(body.x + 150, row0_y, body.w - 150, 28)));
        let row1_y = row0_y + 28 + 8;
        assert_eq!(l.rows[1].0.y, row1_y);
        // the button row at the bottom of the body, 30 high: preview and regenerate left, then from the right
        // run, (6), cancel, (6), edit, (6), reset
        let buttons_y = body.y + body.h - 30;
        assert_eq!(l.preview, Rect::new(body.x, buttons_y, 60, 30));
        assert_eq!(l.regenerate, Rect::new(body.x + 60, buttons_y, 70, 30));
        assert_eq!(l.run.x + l.run.w, body.x + body.w);
        assert_eq!(l.cancel.x + l.cancel.w, l.run.x - 6);
        assert_eq!(l.edit.x + l.edit.w, l.cancel.x - 6);
        assert_eq!(l.reset.x + l.reset.w, l.edit.x - 6);
        assert_eq!(l.reset.x, l.edit.x - 6 - 60);
    }
}

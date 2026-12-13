//! Port of the rules of `src/ui/KeyFocus.cpp`: mouse-only controls never keep the keyboard, and a character typed just
//! after a text field lost the focus goes back into it. The JUCE focus listeners and component casts are the host;
//! [`ControlKind`] is what its casts find.

/// What a component is, for these rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlKind {
    #[default]
    Other,
    TextEditor,
    Button,
    ComboBox,
    /// a part of a drop-down (its label)
    ComboBoxChild,
}

/// A drop-down or a button: controls that have nothing to do with the keys here.
pub fn is_mouse_only_control(kind: ControlKind) -> bool {
    if kind == ControlKind::TextEditor {
        return false;
    }
    matches!(kind, ControlKind::Button | ControlKind::ComboBox | ControlKind::ComboBoxChild)
}

/// Whether the focus of a mouse-only control must go back: not the root itself, not an editable drop-down that types,
/// and the control is inside the root or a panel window.
pub fn should_give_back(kind: ControlKind, focused_is_root: bool, combo_editable: bool, inside_root: bool, inside_panel_window: bool) -> bool {
    if !is_mouse_only_control(kind) || focused_is_root {
        return false;
    }
    if kind == ControlKind::ComboBox && combo_editable {
        return false;
    }
    inside_root || inside_panel_window
}

/// What giving the focus back does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveBack {
    None,
    /// the root takes the keyboard (it is showing)
    RootFocus,
    /// the control gives the focus away (a hidden root, or a panel window)
    FocusedGiveAway,
}

pub fn give_back_action(kind: ControlKind, root_showing: bool, inside_root: bool, inside_panel_window: bool, combo_editable: bool, focused_is_root: bool) -> GiveBack {
    if !should_give_back(kind, focused_is_root, combo_editable, inside_root, inside_panel_window) {
        return GiveBack::None;
    }
    if inside_root {
        if root_showing { GiveBack::RootFocus } else { GiveBack::FocusedGiveAway }
    } else {
        GiveBack::FocusedGiveAway
    }
}

/// Esc while such a control holds the keyboard: gives it back (true when it did).
pub fn release_on_escape(action: GiveBack) -> bool {
    action != GiveBack::None
}

/// A key the type-into-field rule reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub text_char: char,
    pub ctrl: bool,
    pub alt: bool,
    pub command: bool,
}

/// The text field that had the keyboard last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextWatch {
    pub current: Option<u64>,
    pub left: Option<u64>,
    pub left_at: f64,
}

impl TextWatch {
    /// A focus change: a field (or a component inside one), or something else.
    pub fn focus_changed(&mut self, focused_field: Option<u64>, mouse_dragging: bool, mouse_down: bool, now_ms: f64) {
        if let Some(field) = focused_field {
            self.current = Some(field);
            self.left = None;
            return;
        }
        if self.current.is_some() && !mouse_dragging && !mouse_down {
            self.left = self.current;
            self.left_at = now_ms;
        } else {
            self.left = None;
        }
        self.current = None;
    }

    /// A plain character typed into the field that just lost the keyboard: Some(c) when it goes back in.
    pub fn type_into_field_just_left(
        &mut self,
        key: Key,
        now_ms: f64,
        grace_ms: f64,
        field_showing: bool,
        field_enabled: bool,
        field_read_only: bool,
        focused_is_text_editor: bool,
    ) -> Option<char> {
        let field = self.left?;
        let _ = field;
        if now_ms - self.left_at > grace_ms {
            return None;
        }
        let c = key.text_char;
        if key.ctrl || key.alt || key.command || c < ' ' || c == '\u{7f}' {
            return None;
        }
        if !field_showing || !field_enabled || field_read_only || focused_is_text_editor {
            return None;
        }
        self.left = None;
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> Key {
        Key { text_char: c, ctrl: false, alt: false, command: false }
    }

    #[test]
    fn mouse_only_controls() {
        assert!(is_mouse_only_control(ControlKind::Button));
        assert!(is_mouse_only_control(ControlKind::ComboBox));
        assert!(is_mouse_only_control(ControlKind::ComboBoxChild));
        assert!(!is_mouse_only_control(ControlKind::TextEditor));
        assert!(!is_mouse_only_control(ControlKind::Other));
        assert!(!should_give_back(ControlKind::Other, false, false, true, false));
        assert!(!should_give_back(ControlKind::Button, true, false, true, false)); // the root itself
        assert!(should_give_back(ControlKind::Button, false, false, true, false));
        assert!(should_give_back(ControlKind::Button, false, false, false, true)); // a panel window
        assert!(!should_give_back(ControlKind::Button, false, false, false, false));
        assert!(!should_give_back(ControlKind::ComboBox, false, true, true, false)); // an editable drop-down types
        assert!(should_give_back(ControlKind::ComboBox, false, false, true, false));
    }

    #[test]
    fn give_back_actions() {
        assert_eq!(give_back_action(ControlKind::Button, true, true, false, false, false), GiveBack::RootFocus);
        assert_eq!(give_back_action(ControlKind::Button, false, true, false, false, false), GiveBack::FocusedGiveAway);
        assert_eq!(give_back_action(ControlKind::Button, true, false, true, false, false), GiveBack::FocusedGiveAway);
        assert_eq!(give_back_action(ControlKind::Button, true, false, false, false, false), GiveBack::None);
        assert!(!release_on_escape(GiveBack::None));
        assert!(release_on_escape(GiveBack::RootFocus));
        assert!(release_on_escape(GiveBack::FocusedGiveAway));
    }

    #[test]
    fn typing_just_after_a_field_left() {
        let mut w = TextWatch::default();
        w.focus_changed(Some(7), false, false, 100.0);
        assert_eq!((w.current, w.left), (Some(7), None));
        w.focus_changed(None, true, false, 110.0); // a mouse drag: not "left"
        assert_eq!((w.current, w.left), (None, None));
        w.focus_changed(Some(8), false, false, 120.0);
        w.focus_changed(None, false, false, 130.0);
        assert_eq!(w.left, Some(8));
        assert_eq!(w.left_at, 130.0);
        // too late
        assert_eq!(w.type_into_field_just_left(key('a'), 600.0, 400.0, true, true, false, false), None);
        // a plain letter goes back in
        assert_eq!(w.type_into_field_just_left(key('A'), 140.0, 400.0, true, true, false, false), Some('A'));
        assert_eq!(w.left, None); // once
        assert_eq!(w.type_into_field_just_left(key('B'), 150.0, 400.0, true, true, false, false), None);
        // the refusals
        for (k, showing, enabled, readonly, focused_editor) in [
            (Key { text_char: 'x', ctrl: true, alt: false, command: false }, true, true, false, false),
            (Key { text_char: 'x', ctrl: false, alt: true, command: false }, true, true, false, false),
            (Key { text_char: 'x', ctrl: false, alt: false, command: true }, true, true, false, false),
            (key('\u{1}'), true, true, false, false),
            (key('\u{7f}'), true, true, false, false),
            (key('x'), false, true, false, false),
            (key('x'), true, false, false, false),
            (key('x'), true, true, true, false),
            (key('x'), true, true, false, true),
        ] {
            let mut w = TextWatch { left: Some(1), left_at: 0.0, current: None };
            assert_eq!(w.type_into_field_just_left(k, 10.0, 400.0, showing, enabled, readonly, focused_editor), None);
        }
    }
}

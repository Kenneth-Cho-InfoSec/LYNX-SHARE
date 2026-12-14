//! Port of `src/core/UndoKeys.h`: what the two undo shortcuts do (round 190b, issue #140;
//! round 190mz, issue #214).
//!
//! - FL's Edit › Undo (`edit.undo`, Ctrl+Z): undoes the last step, or redoes one when
//!   something is undone, so pressing it again and again swaps between the last two states.
//! - FL's Edit › Undo backwards (`edit.undoBackwards`, Ctrl+Alt+Z): one more step back
//!   each time.
//! - Settings › General › "Alternate undo mode" swaps the two shortcuts: Ctrl+Z walks back
//!   through the history (classic undo) and Ctrl+Alt+Z is the undo/redo key.
//! - Redo (Ctrl+Y / Ctrl+Shift+Z, a LYNX extra) always redoes one step, in both modes.
//!
//! FL 2026 ships with "Alternate undo mode" ON (round 190mz), so Ctrl+Z steps back through
//! the history out of the box.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    None,
    Undo,
    Redo,
}

/// FL's Undo: undo, or redo when the last thing done was an undo.
pub const fn toggle(can_undo: bool, can_redo: bool) -> Step {
    if can_redo {
        Step::Redo
    } else if can_undo {
        Step::Undo
    } else {
        Step::None
    }
}

/// FL's Undo backwards: always a step further back.
pub const fn backwards(can_undo: bool) -> Step {
    if can_undo {
        Step::Undo
    } else {
        Step::None
    }
}

/// The "Undo" shortcut (`edit.undo`, Ctrl+Z) and the toolbar's Undo button.
pub const fn undo_key(alternate_mode: bool, can_undo: bool, can_redo: bool) -> Step {
    if alternate_mode {
        backwards(can_undo)
    } else {
        toggle(can_undo, can_redo)
    }
}

/// The "Undo backwards" shortcut (`edit.undoBackwards`, Ctrl+Alt+Z).
pub const fn backwards_key(alternate_mode: bool, can_undo: bool, can_redo: bool) -> Step {
    if alternate_mode {
        toggle(can_undo, can_redo)
    } else {
        backwards(can_undo)
    }
}

/// FL 2026's default for "Alternate undo mode" (round 190mz): on, in every layout.
pub const ALTERNATE_MODE_DEFAULT: bool = true;

/// The saved setting (ui-options.txt). `"alternateUndoMode"` is round 190mz's key and wins
/// wherever it is in the file. Before it, every version wrote `"alternateUndo"` with the old
/// default (off) whether or not anyone had touched the switch, so an old 0 means "never
/// chosen" and gives the new default; an old 1 was a choice and stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsReader {
    pub alternate: bool,
    pub saw_current_key: bool,
}

impl Default for SettingsReader {
    fn default() -> Self {
        Self {
            alternate: ALTERNATE_MODE_DEFAULT,
            saw_current_key: false,
        }
    }
}

impl SettingsReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn legacy_key(&mut self, on: bool) {
        if !self.saw_current_key {
            self.alternate = on || ALTERNATE_MODE_DEFAULT;
        }
    }

    pub fn current_key(&mut self, on: bool) {
        self.alternate = on;
        self.saw_current_key = true;
    }
}

/// FL 2026's Edit menu (round 190mz): "Undo <step>", and "Redo <step>" while something is
/// undone. The shortcut shown beside each is the key that does it now, so it changes with
/// the mode and the history. The Clip-launch and Simple layouts show Live's form: both
/// items always, and Redo with Ctrl+Y (`edit.redo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub shown: bool,
    pub enabled: bool,
    /// The history entry it names; -1: none.
    pub step: i32,
    /// The key map action whose key is shown beside it.
    pub action: Option<&'static str>,
}

impl Default for MenuItem {
    fn default() -> Self {
        Self {
            shown: false,
            enabled: false,
            step: -1,
            action: None,
        }
    }
}

pub const fn undo_menu_item(alternate_mode: bool, position: i32, can_undo: bool, can_redo: bool) -> MenuItem {
    MenuItem {
        shown: true,
        enabled: can_undo,
        step: if can_undo { position } else { -1 },
        action: Some(if alternate_mode || !can_redo {
            "edit.undo"
        } else {
            "edit.undoBackwards"
        }),
    }
}

pub const fn redo_menu_item(alternate_mode: bool, live_style: bool, position: i32, can_redo: bool) -> MenuItem {
    MenuItem {
        shown: can_redo || live_style,
        enabled: can_redo,
        step: if can_redo { position + 1 } else { -1 },
        action: Some(if live_style {
            "edit.redo"
        } else if alternate_mode {
            "edit.undoBackwards"
        } else {
            "edit.undo"
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Undo190bTests.inc's history, plus round 190mz's edit (which drops undone steps)
    #[derive(Default)]
    struct History {
        size: i32,
        undone: i32,
    }

    impl History {
        fn can_undo(&self) -> bool {
            self.undone < self.size
        }
        fn can_redo(&self) -> bool {
            self.undone > 0
        }
        fn apply(&mut self, s: Step) {
            if s == Step::Undo && self.can_undo() {
                self.undone += 1;
            } else if s == Step::Redo && self.can_redo() {
                self.undone -= 1;
            }
        }
        fn ctrl_z(&mut self, alternate: bool) {
            self.apply(undo_key(alternate, self.can_undo(), self.can_redo()));
        }
        fn ctrl_alt_z(&mut self, alternate: bool) {
            self.apply(backwards_key(alternate, self.can_undo(), self.can_redo()));
        }
        fn redo(&mut self) {
            self.apply(if self.can_redo() { Step::Redo } else { Step::None });
        }
        fn edit(&mut self) {
            self.size = self.size - self.undone + 1;
            self.undone = 0;
        }
    }

    // tests/Undo190bTests.inc: u190b_default_mode_ctrl_z_toggles_and_ctrl_alt_z_walks_back
    #[test]
    fn u190b_default_mode_ctrl_z_toggles_and_ctrl_alt_z_walks_back() {
        let mut h = History { size: 5, undone: 0 };
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        for i in 2..=5 {
            h.ctrl_alt_z(false);
            assert_eq!(h.undone, i);
        }
        h.ctrl_alt_z(false);
        assert_eq!(h.undone, 5);
        h.ctrl_z(false);
        assert_eq!(h.undone, 4);
        h.ctrl_z(false);
        assert_eq!(h.undone, 3);
        let mut empty = History::default();
        empty.ctrl_z(false);
        empty.ctrl_alt_z(false);
        assert_eq!(empty.undone, 0);
    }

    // tests/Undo190bTests.inc: u190b_alternate_mode_ctrl_z_walks_the_history
    #[test]
    fn u190b_alternate_mode_ctrl_z_walks_the_history() {
        let mut h = History { size: 5, undone: 0 };
        for i in 1..=5 {
            h.ctrl_z(true);
            assert_eq!(h.undone, i);
        }
        h.ctrl_z(true);
        assert_eq!(h.undone, 5); // (the first step: nothing further)
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 4);
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 3);
        h.redo();
        h.redo();
        h.redo();
        assert_eq!(h.undone, 0);
        h.redo();
        assert_eq!(h.undone, 0);
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 1);
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 0);
    }

    // tests/Undo190mzTests.inc: u190mz_alternate_mode_is_on_by_default_and_old_files_migrate
    #[test]
    fn u190mz_alternate_mode_is_on_by_default_and_old_files_migrate() {
        assert!(ALTERNATE_MODE_DEFAULT);
        {
            let r = SettingsReader::new(); // no settings file, or a file without either key
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new();
            r.legacy_key(false); // old default, never chosen: FL 2026's default now
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new();
            r.legacy_key(true); // the user's choice: kept
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new(); // current key wins, before or after the old one
            r.current_key(false);
            r.legacy_key(true);
            assert!(!r.alternate);
            let mut s = SettingsReader::new();
            s.legacy_key(true);
            s.current_key(false);
            assert!(!s.alternate);
            let mut t = SettingsReader::new();
            t.legacy_key(false);
            t.current_key(true);
            assert!(t.alternate);
        }
    }

    // tests/Undo190mzTests.inc: u190mz_issue214_ctrl_z_keeps_going_back_by_default
    #[test]
    fn u190mz_issue214_ctrl_z_keeps_going_back_by_default() {
        let mode = ALTERNATE_MODE_DEFAULT;
        let mut h = History { size: 4, undone: 0 };
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        assert_eq!(h.undone, 2);
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        h.ctrl_z(mode); // (at the first state: nothing more, and no redo either)
        assert_eq!(h.undone, 4);
        h.redo();
        assert_eq!(h.undone, 3);
        h.redo();
        h.redo();
        h.redo();
        h.redo();
        assert_eq!(h.undone, 0);
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        h.edit();
        assert_eq!((h.size, h.undone), (3, 0));
        h.ctrl_z(mode);
        assert_eq!(h.undone, 1);
        h.ctrl_z(mode);
        assert_eq!(h.undone, 2);
    }

    // tests/Undo190mzTests.inc: u190mz_toggle_mode_edge_cases_from_the_report
    #[test]
    fn u190mz_toggle_mode_edge_cases_from_the_report() {
        let mut h = History { size: 4, undone: 0 };
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false); // in toggle mode it redoes, by design
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        h.redo();
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_alt_z(false);
        h.ctrl_alt_z(false);
        assert_eq!(h.undone, 3);
        h.ctrl_z(false);
        h.ctrl_z(false);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.edit();
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        h.ctrl_z(true);
        assert_eq!(h.undone, 2);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
    }

    // tests/Undo190mzTests.inc: u190mz_edit_menu_names_the_step_with_the_key_that_does_it
    #[test]
    fn u190mz_edit_menu_names_the_step_with_the_key_that_does_it() {
        // history of 4 states (position 3 = the newest), nothing undone; FL alternate mode
        let u = undo_menu_item(true, 3, true, false);
        let r = redo_menu_item(true, false, 3, false);
        assert!(u.shown && u.enabled && u.step == 3 && u.action == Some("edit.undo"));
        assert!(!r.shown);
        // one undone: Undo names step 2 with Ctrl+Z, Redo names step 3 with Ctrl+Alt+Z
        let u = undo_menu_item(true, 2, true, true);
        let r = redo_menu_item(true, false, 2, true);
        assert!(u.step == 2 && u.action == Some("edit.undo"));
        assert!(r.shown && r.enabled && r.step == 3 && r.action == Some("edit.undoBackwards"));
        // FL's toggle mode: Ctrl+Z until something is undone, then Undo shows
        // Ctrl+Alt+Z and Redo Ctrl+Z
        assert_eq!(undo_menu_item(false, 3, true, false).action, Some("edit.undo"));
        assert_eq!(undo_menu_item(false, 2, true, true).action, Some("edit.undoBackwards"));
        assert_eq!(redo_menu_item(false, false, 2, true).action, Some("edit.undo"));
        // nothing to undo: FL's greyed "Undo" with Ctrl+Z
        let u = undo_menu_item(true, 0, false, false);
        assert!(u.shown && !u.enabled && u.step == -1 && u.action == Some("edit.undo"));
        // Clip-launch / Simple: Live's form, Redo always there, on Ctrl+Y in both modes
        for alternate in [true, false] {
            let r = redo_menu_item(alternate, true, 3, false);
            assert!(r.shown && !r.enabled && r.step == -1 && r.action == Some("edit.redo"));
            let r = redo_menu_item(alternate, true, 2, true);
            assert!(r.enabled && r.step == 3 && r.action == Some("edit.redo"));
        }
    }
}

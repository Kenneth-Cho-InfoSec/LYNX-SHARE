//! What the two undo shortcuts do (round 190b, issue #140; FL evidence in `docs/analise/REA_rodada167k.md` §4).
//! - FL's Edit › Undo (UndoAction, Ctrl+Z): undoes the last step, or redoes one when something is undone, so pressing
//!   it again and again swaps between the last two states ("undo/redo on the same shortcut").
//! - FL's Edit › Undo backwards (UndoBackwardsAction, Ctrl+Alt+Z): one more step back each time.
//! - Settings › General › "Alternate undo mode" (AlternateUndoBox) swaps the two shortcuts: Ctrl+Z walks back through
//!   the history (classic undo) and Ctrl+Alt+Z is the undo/redo key.
//! - Redo (Ctrl+Y / Ctrl+Shift+Z, a LYNX extra) always redoes one step, in both modes.
//!
//! Round 190mz (issue #214): FL 2026 (26.1.7) ships with "Alternate undo mode" ON, so Ctrl+Z steps back through the
//! history out of the box (as in Live, BandLab and most programs). Evidence: the option's variable is a typed constant
//! initialised to 1 (FLEngine_x64.dll .data 0x15452d0, reached through 0x15e2f18); its loader (FUN_0119f820) reads
//! HKCU\Software\Image-Line\Shared\General "Alternate undo mode" with the variable's own value as the default, and only
//! the check box (FUN_0135d5d0) writes it otherwise. Rounds 167k / 190b had read the form's check box (no "Checked" in
//! the DFM) as "off". Shots of FL's General › Undo history panel and its Edit menu are in the C++ tree's records.
//!
//! Port of `core/UndoKeys.h`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    None,
    Undo,
    Redo,
}

/// FL's Undo: undo, or redo when the last thing done was an undo.
pub fn toggle(can_undo: bool, can_redo: bool) -> Step {
    if can_redo {
        Step::Redo
    } else if can_undo {
        Step::Undo
    } else {
        Step::None
    }
}

/// FL's Undo backwards: always a step further back.
pub fn backwards(can_undo: bool) -> Step {
    if can_undo {
        Step::Undo
    } else {
        Step::None
    }
}

/// The "Undo" shortcut (edit.undo, Ctrl+Z) and the toolbar's Undo button.
pub fn undo_key(alternate_mode: bool, can_undo: bool, can_redo: bool) -> Step {
    if alternate_mode {
        backwards(can_undo)
    } else {
        toggle(can_undo, can_redo)
    }
}

/// The "Undo backwards" shortcut (edit.undoBackwards, Ctrl+Alt+Z).
pub fn backwards_key(alternate_mode: bool, can_undo: bool, can_redo: bool) -> Step {
    if alternate_mode {
        toggle(can_undo, can_redo)
    } else {
        backwards(can_undo)
    }
}

/// FL 2026's default for "Alternate undo mode" (round 190mz): on, in every layout.
pub const ALTERNATE_MODE_DEFAULT: bool = true;

// The saved setting (ui-options.txt). "alternateUndoMode" is round 190mz's key and wins wherever it is in the file.
// Before it, every version wrote "alternateUndo" with the old default (off) whether or not anyone had touched the
// switch, so an old 0 means "never chosen" and gives the new default; an old 1 was a choice and stays.
#[derive(Clone, Copy, Debug)]
pub struct SettingsReader {
    pub alternate: bool,
    pub saw_current_key: bool,
}

impl Default for SettingsReader {
    fn default() -> Self {
        Self { alternate: ALTERNATE_MODE_DEFAULT, saw_current_key: false }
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

// FL 2026's Edit menu (round 190mz): "Undo <step>", and "Redo <step>" while something is undone. The shortcut shown
// beside each is the key that does it now, so it changes with the mode and the history:
//   - default mode: Undo shows Ctrl+Z while nothing is undone, then Ctrl+Alt+Z; Redo shows Ctrl+Z (the undo/redo key);
//   - alternate mode: Undo shows Ctrl+Z, Redo shows Ctrl+Alt+Z.
// The Clip-launch and Simple layouts show Live's form: both items always, "Nothing to undo" / "Nothing to redo" when
// there is none, and Redo with Ctrl+Y (edit.redo), the redo key of Live and BandLab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub shown: bool,
    pub enabled: bool,
    /// The history entry it names (AudioEngine::getHistoryLabel); -1: none.
    pub step: i32,
    /// The key map action whose key is shown beside it.
    pub action: Option<&'static str>,
}

impl Default for MenuItem {
    fn default() -> Self {
        Self { shown: false, enabled: false, step: -1, action: None }
    }
}

pub fn undo_menu_item(alternate_mode: bool, position: i32, can_undo: bool, can_redo: bool) -> MenuItem {
    MenuItem {
        shown: true,
        enabled: can_undo,
        step: if can_undo { position } else { -1 },
        action: Some(if alternate_mode || !can_redo { "edit.undo" } else { "edit.undoBackwards" }),
    }
}

pub fn redo_menu_item(alternate_mode: bool, live_style: bool, position: i32, can_redo: bool) -> MenuItem {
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

    // The u190b::History of tests/Undo190bTests.inc, plus u190mz's edit (a new edit drops what was undone).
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

    // u190b_default_mode_ctrl_z_toggles_and_ctrl_alt_z_walks_back (tests/Undo190bTests.inc)
    #[test]
    fn default_mode_ctrl_z_toggles_and_ctrl_alt_z_walks_back() {
        // FL's default: Ctrl+Z undoes the last step and redoes it when pressed again (what issue #140 describes)
        let mut h = History { size: 5, undone: 0 };
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        // Ctrl+Alt+Z ("Undo backwards") walks down the history, to its first step and no further
        for i in 2..=5 {
            h.ctrl_alt_z(false);
            assert_eq!(h.undone, i);
        }
        h.ctrl_alt_z(false);
        assert_eq!(h.undone, 5);
        // Ctrl+Z then comes forward one step at a time (FL: history position − 1)
        h.ctrl_z(false);
        assert_eq!(h.undone, 4);
        h.ctrl_z(false);
        assert_eq!(h.undone, 3);
        // nothing to undo or redo: nothing happens
        let mut empty = History { size: 0, undone: 0 };
        empty.ctrl_z(false);
        empty.ctrl_alt_z(false);
        assert_eq!(empty.undone, 0);
    }

    // u190b_alternate_mode_ctrl_z_walks_the_history
    #[test]
    fn alternate_mode_ctrl_z_walks_the_history() {
        // "Alternate undo mode": Ctrl+Z is the classic undo, every press one more step back
        let mut h = History { size: 5, undone: 0 };
        for i in 1..=5 {
            h.ctrl_z(true);
            assert_eq!(h.undone, i);
        }
        h.ctrl_z(true);
        assert_eq!(h.undone, 5); // (the first step: nothing further)
        // the mode swaps the two shortcuts (FL): Ctrl+Alt+Z redoes what was undone...
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 4);
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 3);
        // ...and the redo keys redo in both modes
        h.redo();
        h.redo();
        h.redo();
        assert_eq!(h.undone, 0);
        h.redo();
        assert_eq!(h.undone, 0);
        // with nothing undone, Ctrl+Alt+Z is FL's undo/redo key: one step back, then forward again
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 1);
        h.ctrl_alt_z(true);
        assert_eq!(h.undone, 0);
    }

    // u190mz_alternate_mode_is_on_by_default_and_old_files_migrate (tests/Undo190mzTests.inc)
    #[test]
    fn alternate_mode_is_on_by_default_and_old_files_migrate() {
        assert!(ALTERNATE_MODE_DEFAULT); // FL 2026's default (FLEngine .data 0x15452d0 = 1)
        {
            let r = SettingsReader::new(); // no settings file, or a file without either key
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new(); // an older LYNX wrote "alternateUndo=0" (its default, never chosen): FL 2026's default now
            r.legacy_key(false);
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new(); // "alternateUndo=1" was the user's choice: kept
            r.legacy_key(true);
            assert!(r.alternate);
        }
        {
            let mut r = SettingsReader::new(); // round 190mz's key wins, before or after the old one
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
        // MenuItem's C++ defaults: hidden, disabled, naming nothing
        assert_eq!(MenuItem::default(), MenuItem { shown: false, enabled: false, step: -1, action: None });
    }

    // u190mz_issue214_ctrl_z_keeps_going_back_by_default
    #[test]
    fn issue214_ctrl_z_keeps_going_back_by_default() {
        let mode = ALTERNATE_MODE_DEFAULT;
        let mut h = History { size: 4, undone: 0 };
        // the reporter's case: Ctrl+Z twice is two steps back, not undo + redo
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        assert_eq!(h.undone, 2);
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        h.ctrl_z(mode); // (at the first state: nothing more, and no redo either)
        assert_eq!(h.undone, 4);
        // Ctrl+Y / Ctrl+Shift+Z step forward one at a time
        h.redo();
        assert_eq!(h.undone, 3);
        h.redo();
        h.redo();
        h.redo();
        h.redo();
        assert_eq!(h.undone, 0);
        // a new edit after some undos drops the undone steps: Ctrl+Z then undoes the new edit
        h.ctrl_z(mode);
        h.ctrl_z(mode);
        h.edit();
        assert_eq!((h.size, h.undone), (3, 0));
        h.ctrl_z(mode);
        assert_eq!(h.undone, 1);
        h.ctrl_z(mode);
        assert_eq!(h.undone, 2);
    }

    // u190mz_toggle_mode_edge_cases_from_the_report
    #[test]
    fn toggle_mode_edge_cases_from_the_report() {
        // FL's other mode (Alternate undo mode off): what the reporter saw, kept exact for those who want it
        let mut h = History { size: 4, undone: 0 };
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false); // "sometimes when I press Ctrl+Z twice, it seems like it redoes the step": it does, by design
        assert_eq!(h.undone, 0);
        // Ctrl+Y right after the first Ctrl+Z redoes too; then Ctrl+Z undoes again
        h.ctrl_z(false);
        h.redo();
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        // after walking back with Ctrl+Alt+Z, Ctrl+Z comes forward one step per press (FL: position - 1), then undoes again
        h.ctrl_alt_z(false);
        h.ctrl_alt_z(false);
        assert_eq!(h.undone, 3);
        h.ctrl_z(false);
        h.ctrl_z(false);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        // a new edit after an undo: the undone step is gone, so Ctrl+Z undoes the new edit (it can't redo the old one)
        h.edit();
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
        h.ctrl_z(false);
        assert_eq!(h.undone, 0);
        // switching the mode in the middle: the next key follows the new mode
        h.ctrl_z(false);
        h.ctrl_z(true);
        assert_eq!(h.undone, 2);
        h.ctrl_z(false);
        assert_eq!(h.undone, 1);
    }

    // u190mz_edit_menu_names_the_step_with_the_key_that_does_it
    #[test]
    fn edit_menu_names_the_step_with_the_key_that_does_it() {
        // history of 4 states (position 3 = the newest), nothing undone; FL alternate mode (shots: fl-edit-menu-1/-2)
        let u = undo_menu_item(true, 3, true, false);
        let r = redo_menu_item(true, false, 3, false);
        assert!(u.shown && u.enabled && u.step == 3 && u.action == Some("edit.undo"));
        assert!(!r.shown);
        // one undone: Undo names step 2 with Ctrl+Z, Redo names step 3 with Ctrl+Alt+Z
        let u = undo_menu_item(true, 2, true, true);
        let r = redo_menu_item(true, false, 2, true);
        assert!(u.step == 2 && u.action == Some("edit.undo"));
        assert!(r.shown && r.enabled && r.step == 3 && r.action == Some("edit.undoBackwards"));
        // FL's toggle mode (shots: fl-edit-menu-4/-5): Ctrl+Z until something is undone, then Undo shows Ctrl+Alt+Z and
        // Redo Ctrl+Z
        assert_eq!(undo_menu_item(false, 3, true, false).action, Some("edit.undo"));
        assert_eq!(undo_menu_item(false, 2, true, true).action, Some("edit.undoBackwards"));
        assert_eq!(redo_menu_item(false, false, 2, true).action, Some("edit.undo"));
        // nothing to undo: FL's greyed "Undo" with Ctrl+Z (shot fl-edit-menu-0), in either mode
        let u = undo_menu_item(true, 0, false, false);
        assert!(u.shown && !u.enabled && u.step == -1 && u.action == Some("edit.undo"));
        let u = undo_menu_item(false, 0, false, true);
        assert!(u.shown && !u.enabled && u.step == -1 && u.action == Some("edit.undoBackwards"));
        // Clip-launch / Simple: Live's form, Redo always there (greyed: "Nothing to redo"), on Ctrl+Y in both modes
        for alternate in [true, false] {
            let r = redo_menu_item(alternate, true, 3, false);
            assert!(r.shown && !r.enabled && r.step == -1 && r.action == Some("edit.redo"));
            let r = redo_menu_item(alternate, true, 2, true);
            assert!(r.enabled && r.step == 3 && r.action == Some("edit.redo"));
        }
    }
}

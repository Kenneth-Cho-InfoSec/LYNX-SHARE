//! Temporary tools (issue #191 point 1, round 190iu): a tool key held down switches to that tool while it is
//! down; letting go goes back to the tool that was active before. A quick tap still switches for good.
//! Port of `core/TempTool.h`.

use crate::song::playlistviewoptions::EditTool;
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// A tool key held at least this long, or held while the mouse was used, is a temporary switch.
pub const HOLD_MS: u32 = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Editor {
    #[default]
    None,
    Playlist,
    PianoRoll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    pub editor: Editor,
    pub key_code: i32,
    pub previous: EditTool,
    pub held: EditTool,
    pub down_at: u32,
    pub used_mouse: bool,
}

impl Default for Hold {
    fn default() -> Self {
        Self {
            editor: Editor::None,
            key_code: 0,
            previous: EditTool::Pencil,
            held: EditTool::Pencil,
            down_at: 0,
            used_mouse: false,
        }
    }
}

impl Hold {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active(&self) -> bool {
        self.editor != Editor::None
    }

    /// A tool key ran `chosen` in `editor`; `current` was the tool before. A repeat of the key being held changes
    /// nothing. Another key starts a new hold that goes back to the tool from before the first one. Returns true
    /// when a new hold started and the tool actually changed.
    pub fn press(&mut self, editor: Editor, code: i32, current: EditTool, chosen: EditTool, now: u32) -> bool {
        if editor == Editor::None || code == 0 {
            return false;
        }
        if self.active() && self.editor == editor && self.key_code == code {
            return false; // auto-repeat
        }
        let before = if self.active() && self.editor == editor { self.previous } else { current };
        self.editor = editor;
        self.key_code = code;
        self.previous = before;
        self.held = chosen;
        self.down_at = now;
        self.used_mouse = false;
        self.previous != chosen
    }

    /// The mouse was pressed in the editor while the key is down: a temporary use, however short.
    pub fn mouse_used(&mut self) {
        if self.active() {
            self.used_mouse = true;
        }
    }

    /// The key went up. Returns true (and `restore`) when the editor goes back to the previous tool. The hold ends either way.
    pub fn release(&mut self, now: u32, tool_now: EditTool) -> (bool, EditTool) {
        if !self.active() {
            return (false, self.previous);
        }
        let long_enough = now.wrapping_sub(self.down_at) >= HOLD_MS;
        let still_held = tool_now == self.held;
        let restore = self.previous;
        let back = still_held && self.previous != self.held && (long_enough || self.used_mouse);
        *self = Self::default();
        (back, restore)
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // workflow190iu_temporary_tool_hold_tap_repeat_and_mouse
    #[test]
    fn hold_tap_repeat_and_mouse() {
        let mut h = Hold::new();
        // a quick tap: the tool stays
        assert!(h.press(Editor::Playlist, 'C' as i32, EditTool::Pencil, EditTool::Knife, 1000));
        let (back, _) = h.release(1000 + HOLD_MS - 1, EditTool::Knife);
        assert!(!back && !h.active());
        // held: back to the tool before on release; the key's auto-repeats change nothing
        assert!(h.press(Editor::Playlist, 'C' as i32, EditTool::Pencil, EditTool::Knife, 2000));
        assert!(!h.press(Editor::Playlist, 'C' as i32, EditTool::Knife, EditTool::Knife, 2500));
        let (back, restore) = h.release(2000 + HOLD_MS, EditTool::Knife);
        assert!(back && restore == EditTool::Pencil);
        // a short press while the mouse is used is a temporary use too
        assert!(h.press(Editor::PianoRoll, 'D' as i32, EditTool::Brush, EditTool::Eraser, 3000));
        h.mouse_used();
        let (back, restore) = h.release(3050, EditTool::Eraser);
        assert!(back && restore == EditTool::Brush);
        // another tool key during a hold: letting it go returns to the tool from before the first one
        assert!(h.press(Editor::Playlist, 'C' as i32, EditTool::Lasso, EditTool::Knife, 4000));
        assert!(h.press(Editor::Playlist, 'D' as i32, EditTool::Knife, EditTool::Eraser, 4100));
        let (back, restore) = h.release(5000, EditTool::Eraser);
        assert!(back && restore == EditTool::Lasso);
        // a tool picked meanwhile (a click on the tool strip) stays
        assert!(h.press(Editor::Playlist, 'C' as i32, EditTool::Pencil, EditTool::Knife, 6000));
        let (back, _) = h.release(7000, EditTool::Zoom);
        assert!(!back);
        // the key of the tool already in use: nothing to go back to
        assert!(!h.press(Editor::Playlist, 'P' as i32, EditTool::Pencil, EditTool::Pencil, 8000));
        let (back, _) = h.release(9000, EditTool::Pencil);
        assert!(!back);
        // guards: no editor / no key code never start a hold; cancel drops it
        assert!(!h.press(Editor::None, 'C' as i32, EditTool::Pencil, EditTool::Knife, 10_000));
        assert!(!h.press(Editor::Playlist, 0, EditTool::Pencil, EditTool::Knife, 10_000));
        assert!(!h.active());
        assert!(h.press(Editor::Playlist, 'C' as i32, EditTool::Pencil, EditTool::Knife, 11_000));
        h.cancel();
        assert!(!h.active());
        // the switch is off by default (a LYNX extra: FL's tool keys only select)
        assert!(!enabled());
        set_enabled(true);
        assert!(enabled());
        set_enabled(false);
        assert!(!enabled());
    }
}

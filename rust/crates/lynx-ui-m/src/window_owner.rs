//! Port of the rules of `src/ui/WindowOwner.cpp`: keeping secondary windows above the main window, fitting them on
//! the screen, docking / detaching / drawing editors in the main window, and the desktop stacking order.
//!
//! The native window calls (ownership, chrome, activation) are the host's.

use crate::window_fit::{place, Box, Frame};

pub use crate::window_host::Rect;

/// The typical native title bar and borders when no LYNX window is on screen yet.
pub const TYPICAL_FRAME: Frame = Frame { left: 8, top: 32, right: 8, bottom: 8 };

/// The frame LYNX uses for a window: its own once it is on screen, else another LYNX window's (the same window
/// manager draws them), else a typical native title bar.
pub fn window_frame(own: Option<Frame>, other: Option<Frame>) -> Frame {
    own.or(other).unwrap_or(TYPICAL_FRAME)
}

/// Whether docked editors are drawn by the main window right now: only on Windows; `LYNX_EDITORS_IN_MAIN=1` / `0`
/// overrides the setting.
pub fn editors_in_main_now(windows: bool, env: Option<&str>, setting: bool) -> bool {
    if !windows {
        return false;
    }
    match env.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => setting,
    }
}

/// Whether the main window may draw a docked editor instead of a native child window: not a hosted plugin's editor,
/// not a window that asked to keep its own window, not an always-on-top one, and no native view inside.
pub fn main_window_can_draw(keep_own_window: bool, always_on_top: bool, holds_audio_editor: bool, holds_native_view: bool) -> bool {
    !(keep_own_window || always_on_top || holds_audio_editor || holds_native_view)
}

/// What `fitWindowOnScreen` knows about a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FitWindow {
    pub on_desktop: bool,
    pub visible: bool,
    /// A native child of the main window: placed in the workspace, not fitted.
    pub docked: bool,
    pub full_screen: bool,
    pub minimised: bool,
    pub resizable: bool,
    pub bounds: Rect,
    pub frame: Frame,
    /// The usable area of the window's display.
    pub area: Rect,
    pub min_size: (i32, i32),
}

/// The content bounds `fitWindowOnScreen` sets, or `None` when it leaves the window alone.
pub fn fit_window_on_screen(w: FitWindow) -> Option<Rect> {
    if !w.on_desktop || !w.visible || w.docked || w.full_screen || w.minimised {
        return None;
    }
    let mut content = w.bounds;
    if w.resizable {
        let width = content.w.min(w.area.w - w.frame.left - w.frame.right);
        let height = content.h.min(w.area.h - w.frame.top - w.frame.bottom);
        content.w = width.max(w.min_size.0).max(1);
        content.h = height.max(w.min_size.1).max(1);
    }
    let outer = Box::new(
        content.x - w.frame.left,
        content.y - w.frame.top,
        content.w + w.frame.left + w.frame.right,
        content.h + w.frame.top + w.frame.bottom,
    );
    let placed = place(outer, w.area);
    let moved = Rect::new(placed.x + w.frame.left, placed.y + w.frame.top, content.w, content.h);
    (moved != w.bounds).then_some(moved)
}

/// `keepAboveMainWindow`'s first decision: a docked window is placed in the workspace, not owned or fitted.
pub fn keeps_own_place(docked: bool) -> bool {
    !docked
}

/// One desktop window, for the stacking order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackItem {
    pub id: u64,
    /// A native child of the main window (a panel, a docked plugin window).
    pub attached_child: bool,
    /// Above the main window (owned by it, or a child).
    pub above_main: bool,
    pub showing: bool,
    pub always_on_top: bool,
    /// The window system's depth (0 = topmost), when known.
    pub depth: Option<i32>,
}

/// The desktop windows JUCE must list after the main window, back to front: the main window's attached children in
/// their stacking order first, then the windows kept above it in their screen order.
pub fn stacking_order(items: &[StackItem]) -> Vec<u64> {
    let mut children: Vec<&StackItem> = items
        .iter()
        .filter(|i| i.attached_child && i.showing && !i.always_on_top)
        .collect();
    children.sort_by_key(|i| i.depth.unwrap_or(i32::MAX));
    let mut above: Vec<&StackItem> = items
        .iter()
        .filter(|i| !i.attached_child && i.showing && !i.always_on_top && i.above_main)
        .collect();
    // on Windows: the deepest (lowest on the screen) first, so raising them in turn keeps the order
    above.sort_by_key(|i| std::cmp::Reverse(i.depth.unwrap_or(i32::MIN)));
    children.into_iter().chain(above).map(|i| i.id).collect()
}

/// Whether the desktop list already has `wanted` after `main` (`dockstack::listMatches`): `at` gives a window's place
/// in the list, -1 when it is not there.
pub fn list_matches(main: u64, wanted: &[u64], at: impl Fn(u64) -> i32) -> bool {
    let mut last = at(main);
    for &w in wanted {
        let index = at(w);
        if index <= last {
            return false;
        }
        last = index;
    }
    true
}

/// A window that goes away while it is the active one gives the activation back to the main window, not to whatever
/// program the OS picks next (`OwnershipKeeper::componentVisibilityChanged`).
pub fn gives_activation_back_on_hide(visible: bool, active: bool) -> bool {
    !visible && active
}

/// Same, for a window deleted while it is still shown and active (`componentBeingDeleted`).
pub fn gives_activation_back_on_delete(visible: bool, has_peer: bool, foreground: bool) -> bool {
    visible && has_peer && foreground
}

/// `applyOwnership` skips a docked window: its parent is already the main window.
pub fn applies_ownership(docked: bool) -> bool {
    !docked
}

/// Whether Esc closes the window: the switch is on and the window is visible (`closeOnEscape`).
pub fn escape_closes(enabled: bool, visible: bool, is_document_window: bool) -> bool {
    enabled && visible && is_document_window
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_a_window_reachable() {
        let base = FitWindow {
            on_desktop: true,
            visible: true,
            resizable: true,
            bounds: Rect::new(100, -150, 600, 1000),
            frame: Frame { left: 8, top: 32, right: 8, bottom: 8 },
            area: Rect::new(0, 0, 1280, 700),
            min_size: (320, 200),
            ..Default::default()
        };
        // the content is clamped to the screen and the title bar comes back
        let fitted = fit_window_on_screen(base).unwrap();
        assert!(fitted.y >= 0 && fitted.h <= 700 - 40);
        // inside: nothing is touched
        let inside = FitWindow { bounds: Rect::new(100, 100, 600, 400), ..base };
        assert_eq!(fit_window_on_screen(inside), None);
        // docked / hidden / minimised: left alone
        for w in [
            FitWindow { docked: true, ..base },
            FitWindow { visible: false, ..base },
            FitWindow { minimised: true, ..base },
        ] {
            assert_eq!(fit_window_on_screen(w), None);
        }
    }

    #[test]
    fn frames_and_editor_policies() {
        let own = Frame { left: 1, top: 2, right: 3, bottom: 4 };
        let other = Frame { left: 5, top: 6, right: 7, bottom: 8 };
        assert_eq!(window_frame(Some(own), Some(other)), own);
        assert_eq!(window_frame(None, Some(other)), other);
        assert_eq!(window_frame(None, None), TYPICAL_FRAME);

        assert!(editors_in_main_now(true, None, true));
        assert!(!editors_in_main_now(true, Some("0"), true));
        assert!(editors_in_main_now(true, Some("1"), false));
        assert!(!editors_in_main_now(false, Some("1"), true)); // no holes elsewhere

        assert!(main_window_can_draw(false, false, false, false));
        assert!(!main_window_can_draw(true, false, false, false));
        assert!(!main_window_can_draw(false, true, false, false));
        assert!(!main_window_can_draw(false, false, true, false));
        assert!(!main_window_can_draw(false, false, false, true));

        assert!(keeps_own_place(false));
        assert!(!keeps_own_place(true));
    }

    #[test]
    fn stack_order_is_children_then_windows_above() {
        let items = [
            StackItem { id: 1, attached_child: true, above_main: true, showing: true, always_on_top: false, depth: Some(5) },
            StackItem { id: 2, attached_child: true, above_main: true, showing: true, always_on_top: false, depth: Some(2) },
            StackItem { id: 3, attached_child: false, above_main: true, showing: true, always_on_top: false, depth: Some(9) },
            StackItem { id: 4, attached_child: false, above_main: true, showing: true, always_on_top: false, depth: Some(1) },
            StackItem { id: 5, attached_child: false, above_main: false, showing: true, always_on_top: false, depth: Some(0) },
            StackItem { id: 6, attached_child: false, above_main: true, showing: false, always_on_top: false, depth: Some(0) },
            StackItem { id: 7, attached_child: false, above_main: true, showing: true, always_on_top: true, depth: Some(0) },
        ];
        // children by depth (2 then 5), then the above windows from the deepest up (9 then 1)
        assert_eq!(stacking_order(&items), vec![2, 1, 3, 4]);
    }

    #[test]
    fn list_matches_counts_from_the_main_window() {
        let list = [10u64, 2, 3, 4];
        let at = |id: u64| list.iter().position(|&x| x == id).map(|i| i as i32).unwrap_or(-1);
        assert!(list_matches(10, &[2, 3, 4], at));
        assert!(!list_matches(10, &[3, 2], at));
        assert!(!list_matches(10, &[1], at));
        assert!(gives_activation_back_on_hide(false, true));
        assert!(!gives_activation_back_on_hide(true, true));
        assert!(!gives_activation_back_on_hide(false, false));
        assert!(gives_activation_back_on_delete(true, true, true));
        assert!(!gives_activation_back_on_delete(false, true, true));
        assert!(applies_ownership(false) && !applies_ownership(true));
        assert!(escape_closes(true, true, true));
        assert!(!escape_closes(false, true, true));
        assert!(!escape_closes(true, false, true));
    }
}

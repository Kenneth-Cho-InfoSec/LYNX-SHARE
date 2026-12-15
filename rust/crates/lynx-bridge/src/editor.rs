//! The plugin editor window's state (`SandboxWindow` in `engine/SandboxWorker.cpp`): created once, owned
//! above LYNX's main window when the platform can, always on top otherwise, shown / hidden with the
//! parent's stand-in editor.
//!
//! The OS window is behind [`EditorHost`] (JUCE DocumentWindow, native embedding, DPI awareness);
//! [`EditorWidget`] is the portable state and [`FakeEditorHost`] is the test double.

use crate::parent::KeyPress;

/// JUCE's `KeyPress::escapeKey` key code.
pub const ESCAPE_KEY: i32 = 27;

/// The platform window operations the editor widget needs.
pub trait EditorHost {
    /// Creates the top-level window with a native title bar; false when it could not.
    fn create_window(&mut self, title: &str, size: (i32, i32)) -> bool;
    /// Tries to own the window above `owner` (a window handle of the parent process); false when the
    /// platform cannot own a window across processes.
    fn set_owner(&mut self, owner: i64) -> bool;
    /// FL's wrapper Settings › GUI: the editor's DPI awareness and its size in logical pixels.
    fn set_scaling(&mut self, dpi_aware: bool, scale_dimensions: bool);
    fn set_always_on_top(&mut self, on_top: bool);
    fn set_visible(&mut self, visible: bool);
    fn to_front(&mut self);
    fn close(&mut self);
    fn window_visible(&self) -> bool;
    fn window_size(&self) -> (i32, i32);
}

/// The editor window's state and transitions (`SandboxWindow`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorWidget {
    pub created: bool,
    pub visible: bool,
    pub owner: Option<i64>,
    pub always_on_top: bool,
    pub dpi_aware: bool,
    pub scale_dimensions: bool,
    pub size: (i32, i32),
    /// The key currently held (`keyPressed` / `keyStateChanged`): an autorepeat of it is consumed, not
    /// forwarded again (holding Space would toggle LYNX's playback on and off).
    pub held_key: Option<KeyPress>,
}

impl EditorWidget {
    /// The `showEditor` message: create on first use, set ownership / scaling, show and raise. False when
    /// the window could not be created.
    pub fn show(
        &mut self,
        host: &mut dyn EditorHost,
        title: &str,
        size: (i32, i32),
        owner: i64,
        dpi_aware: bool,
        scale_dimensions: bool,
    ) -> bool {
        if !self.created {
            if !host.create_window(title, size) {
                return false;
            }
            self.created = true;
            self.size = size;
        }
        self.dpi_aware = dpi_aware;
        self.scale_dimensions = scale_dimensions;
        host.set_scaling(dpi_aware, scale_dimensions);
        // Windows cannot own a window across processes (it would attach the two input queues), so there
        // it stays on top; elsewhere the owner keeps it above LYNX only.
        let owned = owner != 0 && host.set_owner(owner);
        self.owner = owned.then_some(owner);
        self.always_on_top = !owned;
        host.set_always_on_top(!owned);
        host.set_visible(true);
        host.to_front();
        self.visible = true;
        true
    }

    /// `hideEditor`: hidden, the window is kept for the next show.
    pub fn hide(&mut self, host: &mut dyn EditorHost) {
        if self.visible {
            host.set_visible(false);
            self.visible = false;
        }
    }

    /// The plugin goes: the window is destroyed.
    pub fn close(&mut self, host: &mut dyn EditorHost) {
        if self.created {
            host.close();
            *self = Self::default();
        }
    }

    /// `closeButtonPressed`: the close button only hides the window (the plugin keeps its editor).
    pub fn close_button_pressed(&mut self, host: &mut dyn EditorHost) {
        self.hide(host);
    }

    /// `keyPressed`, always consumed: `Some(key)` is an unused key to forward to the parent as a `key`
    /// message (`onUnusedKey`); `None` is Esc (the window hides, as its close button) or an autorepeat
    /// of the held key.
    pub fn key_pressed(&mut self, host: &mut dyn EditorHost, key: KeyPress) -> Option<KeyPress> {
        if self.held_key == Some(key) {
            return None;
        }
        self.held_key = Some(key);
        if key.code == ESCAPE_KEY {
            self.close_button_pressed(host);
            None
        } else {
            Some(key)
        }
    }

    /// `keyStateChanged`: once the held key is no longer down, the next press of it is a new one.
    pub fn key_state_changed(&mut self, held_still_down: bool) {
        if !held_still_down {
            self.held_key = None;
        }
    }
}

/// How often the macOS follow poll runs (`followLynx.startTimer (250)`: 4× a second).
pub const MAC_FOLLOW_POLL_MS: i32 = 250;

/// One on-screen window as the macOS follow poll reads it (`CGWindowListCopyWindowInfo` entries):
/// owner pid, layer and window number; a key the entry lacks reads as -1, as the C++ `get` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacWindowInfo {
    pub owner_pid: i64,
    pub layer: i64,
    pub number: i64,
}

/// `lynxFrontWindow()` (`engine/SandboxWorker.cpp`): the window number of LYNX's frontmost normal
/// window (front to back: the parent's pid, layer 0); 0 when there is none. A matching window
/// numbered 0 does not stop the search, as the C++ loop's `number == 0` condition does not.
pub fn lynx_front_window(windows: &[MacWindowInfo], parent_pid: i64) -> i64 {
    let mut number: i64 = 0;
    for window in windows {
        if number != 0 {
            break;
        }
        if window.owner_pid == parent_pid && window.layer == 0 {
            number = window.number;
        }
    }
    number
}

/// What one macOS follow-poll tick decides (`SandboxWindow::followLynx`): float above everything
/// while LYNX or this child is the active app, drop to a normal window behind the other app
/// otherwise — just above LYNX's front window, so macOS does not leave it below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacFollowDecision {
    /// Already in the right state: the poll does nothing.
    Unchanged,
    /// `setAlwaysOnTop (true)`.
    Float,
    /// `setAlwaysOnTop (false)`, with no window to order above.
    Normal,
    /// `setAlwaysOnTop (false)` then `orderWindow: NSWindowAbove` relative to this LYNX window.
    NormalAbove(i64),
}

/// One follow-poll decision from the poll's inputs: the frontmost app's pid, LYNX's and this
/// child's pids, the window's current always-on-top state, LYNX's front window (0: none) and
/// whether this window has a native handle yet.
pub fn mac_follow_decision(
    frontmost_pid: i32,
    parent_pid: i32,
    own_pid: i32,
    always_on_top: bool,
    lynx_front_window: i64,
    has_window_handle: bool,
) -> MacFollowDecision {
    let active = frontmost_pid == parent_pid || frontmost_pid == own_pid;
    if active == always_on_top {
        return MacFollowDecision::Unchanged;
    }
    if active {
        MacFollowDecision::Float
    } else if lynx_front_window != 0 && has_window_handle {
        MacFollowDecision::NormalAbove(lynx_front_window)
    } else {
        MacFollowDecision::Normal
    }
}

/// An in-memory [`EditorHost`] recording the calls, for tests.
#[derive(Default)]
pub struct FakeEditorHost {
    pub calls: Vec<String>,
    pub ownable: bool,
    pub creatable: bool,
    visible: bool,
    size: (i32, i32),
    title: String,
}

impl FakeEditorHost {
    /// A host whose platform can own the window and create it.
    pub fn working() -> Self {
        Self { ownable: true, creatable: true, ..Default::default() }
    }
}

impl EditorHost for FakeEditorHost {
    fn create_window(&mut self, title: &str, size: (i32, i32)) -> bool {
        self.calls.push(format!("create {title} {}x{}", size.0, size.1));
        if !self.creatable {
            return false;
        }
        self.title = title.to_owned();
        self.size = size;
        true
    }

    fn set_owner(&mut self, owner: i64) -> bool {
        self.calls.push(format!("owner {owner}"));
        self.ownable
    }

    fn set_scaling(&mut self, dpi_aware: bool, scale_dimensions: bool) {
        self.calls.push(format!("scaling {dpi_aware} {scale_dimensions}"));
    }

    fn set_always_on_top(&mut self, on_top: bool) {
        self.calls.push(format!("on_top {on_top}"));
    }

    fn set_visible(&mut self, visible: bool) {
        self.calls.push(format!("visible {visible}"));
        self.visible = visible;
    }

    fn to_front(&mut self) {
        self.calls.push("front".to_owned());
    }

    fn close(&mut self) {
        self.calls.push("close".to_owned());
        self.visible = false;
    }

    fn window_visible(&self) -> bool {
        self.visible
    }

    fn window_size(&self) -> (i32, i32) {
        self.size
    }
}

impl FakeEditorHost {
    pub fn window_title(&self) -> &str {
        &self.title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_show_creates_owns_and_raises_the_window() {
        let mut host = FakeEditorHost::working();
        let mut widget = EditorWidget::default();
        assert!(widget.show(&mut host, "Synth", (400, 300), 77, false, true));
        assert!(widget.created && widget.visible);
        assert_eq!(widget.owner, Some(77));
        assert!(!widget.always_on_top);
        assert_eq!(widget.dpi_aware, false);
        assert_eq!(widget.scale_dimensions, true);
        assert_eq!(host.window_title(), "Synth");
        assert_eq!(host.window_size(), (400, 300));
        assert_eq!(
            host.calls,
            vec!["create Synth 400x300", "scaling false true", "owner 77", "on_top false", "visible true", "front"]
        );
        assert!(host.window_visible());
    }

    #[test]
    fn the_second_show_does_not_create_again() {
        let mut host = FakeEditorHost::working();
        let mut widget = EditorWidget::default();
        widget.show(&mut host, "Synth", (400, 300), 1, true, false);
        host.calls.clear();
        widget.show(&mut host, "Synth", (400, 300), 2, true, false);
        assert!(!host.calls.iter().any(|c| c.starts_with("create")));
        assert_eq!(widget.owner, Some(2));
    }

    #[test]
    fn without_ownership_the_window_stays_on_top() {
        let mut host = FakeEditorHost { ownable: false, creatable: true, ..Default::default() };
        let mut widget = EditorWidget::default();
        assert!(widget.show(&mut host, "Synth", (10, 10), 77, true, false));
        assert_eq!(widget.owner, None);
        assert!(widget.always_on_top);
        assert!(host.calls.contains(&"on_top true".to_owned()));
        // owner 0 is "no owner" without asking the platform
        let mut widget = EditorWidget::default();
        let mut host = FakeEditorHost::working();
        widget.show(&mut host, "Synth", (10, 10), 0, true, false);
        assert!(widget.always_on_top);
        assert_eq!(host.calls.iter().filter(|c| c.starts_with("owner")).count(), 0);
    }

    #[test]
    fn hide_keeps_the_window_and_close_destroys_it() {
        let mut host = FakeEditorHost::working();
        let mut widget = EditorWidget::default();
        widget.show(&mut host, "Synth", (10, 10), 1, true, false);
        widget.hide(&mut host);
        assert!(widget.created && !widget.visible);
        assert!(!host.window_visible());
        widget.hide(&mut host); // already hidden: no second call
        assert_eq!(host.calls.iter().filter(|c| **c == "visible false").count(), 1);
        widget.show(&mut host, "Synth", (10, 10), 1, true, false); // the same window again
        assert_eq!(host.calls.iter().filter(|c| c.starts_with("create")).count(), 1);
        widget.close(&mut host);
        assert_eq!(widget, EditorWidget::default());
        assert!(host.calls.contains(&"close".to_owned()));
        // after close a show creates a new one
        widget.show(&mut host, "Synth", (10, 10), 1, true, false);
        assert_eq!(host.calls.iter().filter(|c| c.starts_with("create")).count(), 2);
    }

    #[test]
    fn unused_keys_are_forwarded_once_and_escape_hides_the_window() {
        let mut host = FakeEditorHost::working();
        let mut widget = EditorWidget::default();
        widget.show(&mut host, "Synth", (10, 10), 1, true, false);
        let space = KeyPress { code: 32, mods: 0, character: 32 };
        assert_eq!(widget.key_pressed(&mut host, space), Some(space));
        // autorepeat of the held key: consumed, not forwarded again
        assert_eq!(widget.key_pressed(&mut host, space), None);
        widget.key_state_changed(true);
        assert_eq!(widget.key_pressed(&mut host, space), None);
        // released: the next press forwards again
        widget.key_state_changed(false);
        assert_eq!(widget.key_pressed(&mut host, space), Some(space));
        // Esc closes (hides) the window and is not forwarded
        let escape = KeyPress { code: ESCAPE_KEY, mods: 0, character: 27 };
        assert_eq!(widget.key_pressed(&mut host, escape), None);
        assert!(widget.created && !widget.visible);
        assert!(!host.window_visible());
        // the close button hides too (and does not destroy)
        widget.show(&mut host, "Synth", (10, 10), 1, true, false);
        widget.close_button_pressed(&mut host);
        assert!(widget.created && !widget.visible);
    }

    #[test]
    fn the_mac_follow_poll_floats_only_while_lynx_or_the_child_is_active() {
        // SandboxWorker.cpp followLynx: active = frontmost is the parent or this child.
        use MacFollowDecision as D;
        assert_eq!(MAC_FOLLOW_POLL_MS, 250);
        // LYNX (parent pid 10) frontmost, window normal: float.
        assert_eq!(mac_follow_decision(10, 10, 20, false, 99, true), D::Float);
        // This child (pid 20) frontmost: float too.
        assert_eq!(mac_follow_decision(20, 10, 20, false, 99, true), D::Float);
        // Already floating while active: nothing to do.
        assert_eq!(mac_follow_decision(10, 10, 20, true, 99, true), D::Unchanged);
        assert_eq!(mac_follow_decision(20, 10, 20, true, 99, true), D::Unchanged);
        // Another app frontmost while floating: drop to normal, just above LYNX's front window.
        assert_eq!(mac_follow_decision(30, 10, 20, true, 99, true), D::NormalAbove(99));
        // …but with no LYNX window on screen, or no native handle yet, plain normal.
        assert_eq!(mac_follow_decision(30, 10, 20, true, 0, true), D::Normal);
        assert_eq!(mac_follow_decision(30, 10, 20, true, 99, false), D::Normal);
        // Another app frontmost and already normal: nothing to do.
        assert_eq!(mac_follow_decision(30, 10, 20, false, 99, true), D::Unchanged);
        // No frontmost app (0) is another app for this poll.
        assert_eq!(mac_follow_decision(0, 10, 20, true, 99, true), D::NormalAbove(99));
    }

    #[test]
    fn lynx_front_window_is_the_parents_first_normal_window_front_to_back() {
        // SandboxWorker.cpp lynxFrontWindow: owner == getppid() and layer == 0, first match wins;
        // a missing key reads -1 and never matches a real parent pid or layer 0.
        let w = |owner_pid, layer, number| MacWindowInfo { owner_pid, layer, number };
        assert_eq!(lynx_front_window(&[], 10), 0);
        assert_eq!(lynx_front_window(&[w(10, 0, 7), w(10, 0, 9)], 10), 7);
        assert_eq!(lynx_front_window(&[w(20, 0, 7), w(10, 1, 8), w(10, 0, 9)], 10), 9);
        assert_eq!(lynx_front_window(&[w(-1, -1, -1), w(10, 0, 3)], 10), 3);
        // a match numbered 0 does not stop the search (the C++ loop condition)
        assert_eq!(lynx_front_window(&[w(10, 0, 0), w(10, 0, 5)], 10), 5);
        assert_eq!(lynx_front_window(&[w(20, 0, 7)], 10), 0);
    }

    #[test]
    fn a_window_that_cannot_be_created_leaves_the_widget_empty() {
        let mut host = FakeEditorHost { creatable: false, ..Default::default() };
        let mut widget = EditorWidget::default();
        assert!(!widget.show(&mut host, "Synth", (10, 10), 1, true, false));
        assert_eq!(widget, EditorWidget::default());
        assert!(!host.window_visible());
    }
}

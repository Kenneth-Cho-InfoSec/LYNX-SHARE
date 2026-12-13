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
    fn a_window_that_cannot_be_created_leaves_the_widget_empty() {
        let mut host = FakeEditorHost { creatable: false, ..Default::default() };
        let mut widget = EditorWidget::default();
        assert!(!widget.show(&mut host, "Synth", (10, 10), 1, true, false));
        assert_eq!(widget, EditorWidget::default());
        assert!(!host.window_visible());
    }
}
